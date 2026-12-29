//! The quadlet folder.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::io::Read;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

use quadlet::{FileName, FolderPath, QuadletFile, Unit};
use sha2::{Digest, Sha256};

use crate::{Cmd, Error, Result, Transport};

/// Sets `$q` to the quadlet folder and takes it off the arguments. Defines
/// `list`, which runs `find` with the given action on every folder, quadlet
/// and drop-in below the current one.
///
/// Links are followed, because podman does: a git folder is one. Nothing near
/// 1 MB is a quadlet. In `.sooth` there are only notes of sooth 1.
pub(crate) const PRELUDE: &str = r#"
q=${1:-${XDG_CONFIG_HOME:-$HOME/.config}/containers/systemd}
shift
list() {
  find -L . \( -name .git -o -name .sooth \) -prune -o -type d ! -path . "$@" -o -type f -size -1024k \( \
    -name '*.container' -o -name '*.volume' -o -name '*.network' -o -name '*.pod' \
    -o -name '*.kube' -o -name '*.build' -o -name '*.image' -o -path '*.d/*.conf' \
  \) "$@" 2>/dev/null
}
pack() { list -printf '%P\0' | tar --null --no-recursion --ignore-failed-read -T - -chf - 2>/dev/null; }
"#;

/// Shared by writing and removing. `$f` is the file and `$want` the version it
/// should have, empty for none. Exits with 3 and the text if it's another one,
/// or 4 if there is no file.
const EXPECT: &str = r#"
f=$q/$1 want=$2
if [ -L "$f" ]; then f=$(readlink -f -- "$f"); fi
now() { if [ -e "$f" ]; then sha256sum < "$f" | cut -c1-64; fi; }
conflict() { if [ -e "$f" ]; then cat -- "$f"; exit 3; else exit 4; fi; }
[ "$(now)" = "$want" ] || conflict
"#;

/// For changes to more than one file or folder.
const MOVING: &str = r#"
taken() { [ -e "$q/$1" ] || [ -L "$q/$1" ]; }
free() { if taken "$1"; then echo "there is already something called $1" >&2; exit 1; fi; }
move() {
  mkdir -p -- "$(dirname -- "$q/$2")" || return 1
  if [ -L "$q/$1" ]; then ln -sT -- "$(readlink -f -- "$q/$1")" "$q/$2" && rm -- "$q/$1"
  else mv -nT -- "$q/$1" "$q/$2" && ! taken "$1"
  fi
}
# A folder for drop-ins without any is only in the way.
tidy() { case $(dirname -- "$1") in *.d) rmdir -- "$(dirname -- "$q/$1")" 2>/dev/null ;; esac; true; }
"#;

const CONFLICT: i32 = 3;
const NO_FILE: i32 = 4;

/// A path inside the quadlet folder.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FilePath(String);

impl FilePath {
    /// `None` if it could lead outside.
    pub fn parse(path: &str) -> Option<Self> {
        let inside = FolderPath::parse(path).is_ok_and(|p| !p.is_root());
        inside.then(|| Self(path.to_string()))
    }

    pub fn of(unit: &Unit) -> Self {
        Self(unit.folder.join(&unit.name))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Empty for the quadlet folder itself.
    pub fn folder(&self) -> &str {
        self.0.rsplit_once('/').map_or("", |(folder, _)| folder)
    }

    pub fn name(&self) -> &str {
        self.0.rsplit_once('/').map_or(&self.0, |(_, name)| name)
    }

    pub fn is_quadlet(&self) -> bool {
        !in_drop_ins(self.folder()) && FileName::parse(self.name()).is_ok()
    }

    pub fn is_drop_in(&self) -> bool {
        in_drop_ins(self.folder()) && self.name().ends_with(".conf")
    }
}

impl fmt::Display for FilePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Which text a file had, to notice that it has another by now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revision(String);

impl Revision {
    pub fn of(text: &str) -> Self {
        let hash = Sha256::digest(text.as_bytes());
        Self(hash.iter().map(|b| format!("{b:02x}")).collect())
    }

    /// What [`as_str`](Self::as_str) gave.
    pub fn parse(hash: &str) -> Option<Self> {
        let valid = hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
        valid.then(|| Self(hash.to_ascii_lowercase()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Names, sizes and times of everything in the folder. If two are equal,
/// nothing has changed in between.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp(pub(crate) Vec<u8>);

/// Everything podman reads from the quadlet folder.
#[derive(Debug, Clone)]
pub struct Tree {
    /// By name. If several have the same one, podman uses the first and ignores
    /// the others.
    pub units: Vec<Unit>,
    /// The text of each `*.conf` in a folder whose name ends in `.d`.
    pub drop_ins: BTreeMap<FilePath, String>,
    /// Folders for quadlets, empty ones included.
    pub folders: Vec<FolderPath>,
    /// Those with nothing in them at all.
    pub empty: Vec<FolderPath>,
    /// Quadlets and drop-ins that aren't text.
    pub not_text: Vec<FilePath>,
    pub stamp: Stamp,
}

impl Tree {
    /// One with only these files, for asking what podman would make of them.
    pub fn of(files: impl IntoIterator<Item = (FilePath, String)>) -> Self {
        let mut tree = Self::empty(Stamp(Vec::new()));
        for (path, text) in files {
            tree.add(path, text);
        }
        tree.sort();
        tree
    }

    fn empty(stamp: Stamp) -> Self {
        Self {
            units: Vec::new(),
            drop_ins: BTreeMap::new(),
            folders: Vec::new(),
            empty: Vec::new(),
            not_text: Vec::new(),
            stamp,
        }
    }

    fn add(&mut self, path: FilePath, text: String) {
        if path.is_drop_in() {
            self.drop_ins.insert(path, text);
        } else if path.is_quadlet()
            && let (Ok(name), Ok(folder)) = (
                FileName::parse(path.name()),
                FolderPath::parse(path.folder()),
            )
        {
            self.units.push(Unit {
                name,
                folder,
                file: QuadletFile::parse(&text),
            });
        }
    }

    fn sort(&mut self) {
        self.folders.sort();
        // Podman walks through the folders one by one, so `a/b` is before `a-b`.
        self.units.sort_by(|a, b| {
            let (x, y) = (a.folder.as_str().split('/'), b.folder.as_str().split('/'));
            a.name.cmp(&b.name).then_with(|| x.cmp(y))
        });
    }
}

#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    /// The file isn't the one the change was based on. This is what it says
    /// now, or `None` if it's gone.
    #[error("the file has changed in the meantime")]
    Conflict { current: Option<String> },
    #[error(transparent)]
    Other(#[from] Error),
}

#[derive(Debug, Clone)]
pub struct Files {
    transport: Transport,
    /// Empty for the usual one.
    folder: String,
}

impl Files {
    /// The folder podman reads for this user.
    pub fn new(transport: Transport) -> Self {
        Self::at(transport, "")
    }

    /// Another folder, by its full path on that machine.
    pub fn at(transport: Transport, folder: &str) -> Self {
        Self {
            transport,
            folder: folder.to_string(),
        }
    }

    pub(crate) fn transport(&self) -> &Transport {
        &self.transport
    }

    /// `script` with [`PRELUDE`] in front.
    pub(crate) fn script(&self, what: &str, script: &str) -> Cmd {
        Cmd::script(what, &format!("{PRELUDE}{script}")).arg(&self.folder)
    }

    /// The folder's full path, if it's on this machine.
    pub(crate) async fn local_folder(&self) -> Result<Option<PathBuf>> {
        if !matches!(self.transport, Transport::Local) {
            return Ok(None);
        }
        let cmd = self.script("looking for the quadlet folder", "printf %s \"$q\"");
        let path = self.transport.run(cmd).await?.stdout;
        Ok(Some(OsString::from_vec(path).into()))
    }

    /// Reads all of it in one go.
    pub async fn read_tree(&self) -> Result<Tree> {
        // The stamp comes first: a change in between makes it look old, and so
        // is found the next time.
        let cmd = self.script(
            "reading the quadlets",
            "cd \"$q\" 2>/dev/null || { printf '\\0\\0'; exit 0; }\n\
             list -printf '%P\\t%i\\t%s\\t%T@\\n' | sort\n\
             printf '\\0'\n\
             list -type d -empty -printf '%P\\n'\n\
             printf '\\0'\n\
             pack\n\
             exit 0",
        );
        let out = self.transport.run(cmd).await?.stdout;
        let mut parts = out.splitn(3, |b| *b == 0);
        let (Some(stamp), Some(empty), Some(archive)) = (parts.next(), parts.next(), parts.next())
        else {
            return Err(unexpected("the list of files is cut off".to_string()));
        };
        let mut tree =
            unpack(archive, Stamp(stamp.to_vec())).map_err(|e| unexpected(e.to_string()))?;
        let empty = String::from_utf8_lossy(empty);
        let empty = empty
            .lines()
            .filter_map(|path| FolderPath::parse(path).ok());
        tree.empty = empty.filter(|path| tree.folders.contains(path)).collect();
        tree.empty.sort();
        Ok(tree)
    }

    /// To find out whether [`read_tree`](Self::read_tree) is worth repeating.
    pub async fn stamp(&self) -> Result<Stamp> {
        let cmd = self.script(
            "looking for changes",
            "cd \"$q\" 2>/dev/null || exit 0\n\
             list -printf '%P\\t%i\\t%s\\t%T@\\n' | sort",
        );
        Ok(Stamp(self.transport.run(cmd).await?.stdout))
    }

    /// The text of one file, or `None` if there is no such file.
    pub async fn read(&self, path: &FilePath) -> Result<Option<String>> {
        let cmd = self
            .script(
                "reading a file",
                "[ -e \"$q/$1\" ] || exit 4\ncat -- \"$q/$1\"",
            )
            .arg(path.as_str());
        let out = self.transport.output(cmd).await?;
        match out.code {
            0 => String::from_utf8(out.stdout)
                .map(Some)
                .map_err(|_| unexpected(format!("{path} isn't text"))),
            NO_FILE => Ok(None),
            code => Err(failed("reading a file", code, &out.stderr)),
        }
    }

    /// Writes a file in one step: anyone reading it sees the old text or the
    /// new one. `based_on` is the version that was edited, or `None` for a new
    /// file. A new one is readable by others only if it's a quadlet or a
    /// drop-in: an env file can hold passwords.
    pub async fn write(
        &self,
        path: &FilePath,
        text: &str,
        based_on: Option<&Revision>,
    ) -> Result<(), WriteError> {
        let mode = match path.is_quadlet() || path.is_drop_in() {
            true => "644",
            false => "600",
        };
        let script = r#"
d=$(dirname -- "$f")
mkdir -p -- "$d" && t=$(mktemp -- "$d/.sooth-XXXXXX") || exit 1
trap 'rm -f -- "$t"' EXIT
printf %s "$4" > "$t" || exit 1
if [ -n "$want" ]; then
  chmod --reference="$f" -- "$t" && sync -- "$t" || exit 1
  [ "$(now)" = "$want" ] || conflict
  mv -fT -- "$t" "$f" || exit 1
else
  chmod "$3" -- "$t" && sync -- "$t" || exit 1
  # Unlike mv, ln never replaces a file that has just appeared.
  ln -T -- "$t" "$f" 2>/dev/null || { [ ! -e "$f" ] || conflict; mv -nT -- "$t" "$f"; [ ! -e "$t" ] || conflict; }
fi
sync -- "$d"
"#;
        self.change("writing a file", script, path, based_on, |cmd| {
            cmd.arg(mode).arg(text)
        })
        .await
    }

    /// Puts a file into another folder, if it's still this version, and then
    /// those that go `along`, as far as they exist. Never replaces one: if
    /// there is one in the way of any, nothing is moved. A link is moved, and
    /// not what it leads to.
    pub async fn rename(
        &self,
        path: &FilePath,
        to: &FilePath,
        based_on: &Revision,
        along: &[(FilePath, FilePath)],
    ) -> Result<(), WriteError> {
        let script = r#"
from=$1 to=$3
shift 3
check() { while [ $# -gt 0 ]; do if taken "$1"; then free "$2"; fi; shift 2; done; }
check "$from" "$to" "$@"
move "$from" "$to" || exit 1
while [ $# -gt 0 ]; do
  if taken "$1"; then move "$1" "$2" || exit 1; tidy "$1"; fi
  shift 2
done
"#;
        let script = format!("{MOVING}{script}");
        self.change("moving a file", &script, path, Some(based_on), |cmd| {
            let paths = along.iter().flat_map(|(from, to)| [from, to]);
            paths.fold(cmd.arg(to.as_str()), |cmd, path| cmd.arg(path.as_str()))
        })
        .await
    }

    /// Removes a file, if it's still this version, and then those that go
    /// `along`. Of a link only the link: what it leads to isn't sooth's.
    pub async fn remove(
        &self,
        path: &FilePath,
        based_on: &Revision,
        along: &[FilePath],
    ) -> Result<(), WriteError> {
        let script = r#"
rm -- "$q/$1" && tidy "$1" || exit 1
shift 2
for p; do rm -f -- "$q/$p" && tidy "$p" || exit 1; done
"#;
        let script = format!("{MOVING}{script}");
        self.change("removing a file", &script, path, Some(based_on), |cmd| {
            along.iter().fold(cmd, |cmd, path| cmd.arg(path.as_str()))
        })
        .await
    }

    /// Renames a folder with everything in it. Never replaces one. Of a link
    /// only the link gets the new name.
    pub async fn rename_folder(&self, folder: &FolderPath, to: &FolderPath) -> Result<()> {
        let script = r#"
[ -d "$q/$1" ] || { echo "there is no folder called $1" >&2; exit 1; }
free "$2"
move "$1" "$2"
"#;
        let cmd = self.script("renaming the folder", &format!("{MOVING}{script}"));
        let cmd = cmd.arg(folder.as_str()).arg(to.as_str());
        self.transport.run(cmd).await.map(|_| ())
    }

    /// Removes a folder, but only if nothing is in it. Of a link only the link.
    pub async fn remove_folder(&self, folder: &FolderPath) -> Result<()> {
        let script = r#"
d=$q/$1
if [ -L "$d" ]; then exec rm -- "$d"; fi
[ -d "$d" ] || exit 0
rmdir -- "$d" 2>/dev/null && exit 0
n=$(ls -A -- "$d" | wc -l)
printf '%s still has %s\n' "$1" "$(ls -A -- "$d" | head -n 3 | paste -sd ' ')" >&2
[ "$n" -le 3 ] || echo "and $((n - 3)) more" >&2
exit 1
"#;
        let cmd = self.script("removing the folder", script);
        self.transport
            .run(cmd.arg(folder.as_str()))
            .await
            .map(|_| ())
    }

    async fn change(
        &self,
        what: &str,
        script: &str,
        path: &FilePath,
        based_on: Option<&Revision>,
        more: impl FnOnce(Cmd) -> Cmd,
    ) -> Result<(), WriteError> {
        let cmd = self
            .script(what, &format!("{EXPECT}{script}"))
            .arg(path.as_str())
            .arg(based_on.map_or("", |r| &r.0));
        let out = self.transport.output(more(cmd)).await?;
        match out.code {
            0 => Ok(()),
            CONFLICT => Err(WriteError::Conflict {
                current: Some(out.text()),
            }),
            NO_FILE => Err(WriteError::Conflict { current: None }),
            code => Err(failed(what, code, &out.stderr).into()),
        }
    }
}

fn failed(what: &str, code: i32, stderr: &str) -> Error {
    Error::Failed {
        what: what.to_string(),
        code,
        message: stderr.trim().to_string(),
    }
}

fn unexpected(detail: String) -> Error {
    Error::Unexpected {
        what: "the quadlet folder".to_string(),
        detail,
    }
}

fn unpack(archive: &[u8], stamp: Stamp) -> std::io::Result<Tree> {
    let mut tree = Tree::empty(stamp);
    for entry in tar::Archive::new(archive).entries()? {
        let mut entry = entry?;
        let path = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let path = path.trim_end_matches('/');
        // Odd enough names (a line break, say) are left out: nothing else here
        // could address them.
        let Some(file) = FilePath::parse(path) else {
            continue;
        };
        if entry.header().entry_type().is_dir() {
            if !in_drop_ins(path)
                && let Ok(folder) = FolderPath::parse(path)
            {
                tree.folders.push(folder);
            }
            continue;
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes)?;
        let Ok(text) = String::from_utf8(bytes) else {
            tree.not_text.push(file);
            continue;
        };
        tree.add(file, text);
    }
    tree.sort();
    Ok(tree)
}

fn in_drop_ins(folder: &str) -> bool {
    folder.split('/').any(|part| part.ends_with(".d"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revisions_are_what_sha256sum_prints() {
        assert_eq!(
            Revision::of("abc").0,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn units_come_in_the_order_podman_reads_them() {
        let mut archive = tar::Builder::new(Vec::new());
        for path in ["z/w.pod", "a-b/w.pod", "a/b/w.pod", "w.pod", "a.pod"] {
            let mut header = tar::Header::new_gnu();
            header.set_size(0);
            archive.append_data(&mut header, path, &b""[..]).unwrap();
        }
        let tree = unpack(&archive.into_inner().unwrap(), Stamp(Vec::new())).unwrap();
        let paths: Vec<_> = tree.units.iter().map(|u| u.folder.join(&u.name)).collect();
        assert_eq!(
            paths,
            ["a.pod", "w.pod", "a/b/w.pod", "a-b/w.pod", "z/w.pod"]
        );
    }

    #[test]
    fn paths_stay_inside() {
        assert!(FilePath::parse("media/web.container.d/10-a.conf").is_some());
        for bad in ["", "/etc/passwd", "../x", "a/../../x", "a//b"] {
            assert!(FilePath::parse(bad).is_none(), "{bad:?}");
        }
    }
}
