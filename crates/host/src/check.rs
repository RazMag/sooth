//! Trying out a change with podman's own generator before making it.

use std::collections::BTreeMap;

use quadlet::ServiceName;

use crate::files::{FilePath, Files};
use crate::{Error, Result};

/// Where podman puts its generator, depending on the distribution.
pub(crate) const GENERATOR: &str = r#"
g=
for p in /usr/lib/systemd/user-generators/podman-user-generator \
         /usr/libexec/podman/quadlet /usr/lib/podman/quadlet; do
  if [ -x "$p" ]; then g=$p; break; fi
done
"#;

const NO_GENERATOR: i32 = 5;

/// What a change would do. Only what is new: complaints podman already has
/// about other files are left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Check {
    /// Why podman rejects something.
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    /// Services that exist now and wouldn't after the change. Besides units
    /// that are removed or renamed, that's everything in the same folder as a
    /// file podman can't read.
    pub lost: Vec<ServiceName>,
    /// Services that would do something else than now. A file that only moves
    /// changes its service if it has paths that are relative to its folder.
    pub changed: Vec<ServiceName>,
    /// The service podman makes of each quadlet.
    pub generated: BTreeMap<ServiceName, String>,
}

impl Files {
    /// Tries a change on a copy: each path with its new text, or `None` to
    /// remove it. Nothing on the machine changes.
    pub async fn check(&self, changes: &[(FilePath, Option<String>)]) -> Result<Check> {
        self.check_moved(changes, &[]).await
    }

    /// The same if these files or folders get another path, each with the new
    /// one. That a service then uses the new path isn't a change.
    pub async fn check_moved(
        &self,
        changes: &[(FilePath, Option<String>)],
        moved: &[(String, String)],
    ) -> Result<Check> {
        let script = r#"
[ -n "$g" ] || exit 5
w=$(mktemp -d -- "$XDG_RUNTIME_DIR/sooth-check-XXXXXX") || exit 1
trap 'rm -rf -- "$w"' EXIT
# The generator says where a link leads.
w=$(cd -- "$w" && pwd -P) || exit 1
mkdir "$w/old" "$w/new" || exit 1
if [ -d "$q" ]; then
  (cd "$q" && pack) > "$w/tar"
  for v in old new; do tar -xf "$w/tar" -C "$w/$v" || exit 1; done
fi
while [ $# -gt 0 ]; do
  f=$w/new/$2
  if [ "$1" = write ]; then
    mkdir -p -- "$(dirname -- "$f")" && printf %s "$3" > "$f" || exit 1
  else
    rm -f -- "$f"
  fi
  shift 3
done
for v in old new; do
  QUADLET_UNIT_DIRS=$w/$v "$g" -dryrun -user > "$w/$v.out" 2> "$w/$v.err"
done
printf '%s\0%s\0%s\0' "$w" "$q" "$HOME"
for p in old.out old.err new.out new.err; do cat "$w/$p"; printf '\0'; done
"#;
        let what = "checking the change";
        let mut cmd = self.script(what, &format!("{GENERATOR}{script}"));
        for (path, text) in changes {
            let action = if text.is_some() { "write" } else { "remove" };
            cmd = cmd
                .arg(action)
                .arg(path.as_str())
                .arg(text.as_deref().unwrap_or_default());
        }
        let out = self.transport().output(cmd).await?;
        match out.code {
            0 => read(&out.text(), moved).ok_or_else(|| Error::Unexpected {
                what: "podman's generator".to_string(),
                detail: "its answer is cut off".to_string(),
            }),
            NO_GENERATOR => Err(Error::Missing("podman's quadlet generator".to_string())),
            code => Err(Error::Failed {
                what: what.to_string(),
                code,
                message: out.stderr.trim().to_string(),
            }),
        }
    }
}

fn read(output: &str, moved: &[(String, String)]) -> Option<Check> {
    let mut parts = output.split('\0');
    let mut next = || parts.next();
    let (work, folder, home) = (next()?, next()?, next()?);
    let mut run = |name: &str| -> Option<(BTreeMap<ServiceName, String>, Vec<String>)> {
        let copy = format!("{work}/{name}");
        let units = services(&next()?.replace(&copy, folder));
        let said = messages(&next()?.replace(&format!("{copy}/"), ""));
        Some((units, said))
    };
    let (before, known) = run("old")?;
    let (generated, said) = run("new")?;
    let (warnings, errors) = said
        .into_iter()
        .filter(|m| !known.contains(m))
        .partition(|m| m.starts_with("Warning: "));
    // Where the file is makes no difference by itself.
    let what_it_does = |text: &str| -> String {
        let lines = text.lines().filter(|l| !l.starts_with("SourcePath="));
        let text = lines.collect::<Vec<_>>().join("\n");
        text.replace("%h/", &format!("{home}/"))
    };
    let elsewhere = |text: String| {
        moved.iter().fold(text, |text, (from, to)| {
            let (from, to) = (format!("{folder}/{from}"), format!("{folder}/{to}"));
            with_path(&text, &from, &to)
        })
    };
    let changed = before.iter().filter(|(service, text)| {
        let after = generated.get(service);
        after.is_some_and(|after| what_it_does(after) != elsewhere(what_it_does(text)))
    });
    Some(Check {
        changed: changed.map(|(service, _)| service.clone()).collect(),
        errors,
        warnings,
        lost: before
            .into_keys()
            .filter(|s| !generated.contains_key(s))
            .collect(),
        generated,
    })
}

/// `text` with one path in place of another, also at the beginning of longer
/// ones: `/q/a/x` begins with `/q/a`, but `/q/ab` doesn't.
fn with_path(text: &str, from: &str, to: &str) -> String {
    let mut out = String::new();
    let mut parts = text.split(from);
    out.push_str(parts.next().unwrap_or_default());
    for part in parts {
        let more = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '@' | '\\');
        out.push_str(if part.starts_with(more) { from } else { to });
        out.push_str(part);
    }
    out
}

/// `---web.service---`, then its text, and so on.
fn services(output: &str) -> BTreeMap<ServiceName, String> {
    let mut out = BTreeMap::new();
    let mut current: Option<&mut String> = None;
    for line in output.lines() {
        let name = line
            .strip_prefix("---")
            .and_then(|l| l.strip_suffix("---"))
            .and_then(ServiceName::parse);
        if let Some(name) = name {
            current = Some(out.entry(name).or_default());
        } else if let Some(text) = current.as_mut() {
            text.push_str(line);
            text.push('\n');
        }
    }
    out
}

/// What the generator says about files, one message each, without the parts
/// that differ from run to run.
fn messages(stderr: &str) -> Vec<String> {
    stderr
        .lines()
        .map(|line| match line.split_once("]: ") {
            Some((name, rest)) if name.starts_with("quadlet-generator[") => rest,
            _ => line,
        })
        .map(str::trim)
        .filter(|m| {
            !m.is_empty()
                && !m.starts_with("Loading source ")
                && !m.starts_with("No files parsed from")
                && *m != "processing encountered some errors"
        })
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_only_what_is_new() {
        let old_out =
            "---a.service---\n[Unit]\nSourcePath=/w/old/a.container\n---b.service---\nx\n";
        let old_err = "quadlet-generator[1]: Loading source unit file /w/old/a.container\nquadlet-generator[1]: converting \"c.container\": bad in /w/old/c.container\n";
        let new_out = "---a.service---\n[Unit]\nSourcePath=/w/new/a.container\n";
        let new_err = "quadlet-generator[2]: Loading source drop-in file /w/new/a.container.d/x.conf\nquadlet-generator[2]: Warning: a.container specifies x\nquadlet-generator[2]: converting \"c.container\": bad in /w/new/c.container\nerror loading \"/w/new/b.container\", line 1\nquadlet-generator[2]: processing encountered some errors\n";
        let text = format!("/w\0/q\0/h\0{old_out}\0{old_err}\0{new_out}\0{new_err}\0");
        let service = |n: &str| ServiceName::parse(n).unwrap();
        assert_eq!(
            read(&text, &[]),
            Some(Check {
                errors: vec!["error loading \"b.container\", line 1".into()],
                warnings: vec!["Warning: a.container specifies x".into()],
                lost: vec![service("b.service")],
                // It's only in another place.
                changed: vec![],
                generated: BTreeMap::from([(
                    service("a.service"),
                    "[Unit]\nSourcePath=/q/a.container\n".into()
                )]),
            })
        );
        assert_eq!(read("/w\0/q\0/h\0cut", &[]), None);
    }

    #[test]
    fn a_path_that_moves_along_is_no_change() {
        let run = |folder: &str, copy: &str| {
            format!(
                "---a.service---\nExecStart=podman --env-file {copy}/{folder}/a.env -v {copy}/ab:/x\n\0\0"
            )
        };
        let text = format!("/w\0/h/q\0/h\0{}{}", run("a", "/w/old"), run("b", "/w/new"));
        let changed = |moved: &[(String, String)]| read(&text, moved).unwrap().changed.len();
        assert_eq!(changed(&[]), 1);
        assert_eq!(changed(&[("a".into(), "b".into())]), 0);
        assert_eq!(changed(&[("a/a.env".into(), "b/a.env".into())]), 0);
        // Something else that leads there isn't changed with it.
        let same = "---a.service---\nExecStart=podman --env-file %h/q/a/a.env\n\0\0";
        let text = format!("/w\0/h/q\0/h\0{same}{same}");
        let changed = read(&text, &[("a".into(), "b".into())]).unwrap().changed;
        assert_eq!(changed.len(), 1);
        assert_eq!(with_path("/q/ab /q/a", "/q/a", "/q/c"), "/q/ab /q/c");
    }
}
