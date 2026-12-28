//! Reading quadlets from a folder.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use host::files::FilePath;

/// The quadlets and drop-ins in a folder, by their paths in the quadlet folder.
#[derive(Debug, Default)]
pub(crate) struct Quadlets {
    pub(crate) texts: BTreeMap<FilePath, String>,
    pub(crate) not_text: Vec<FilePath>,
}

/// Nothing larger is a quadlet, as for the rest of sooth.
const LARGEST: u64 = 1024 * 1024;

impl Quadlets {
    /// Links are followed, because podman does. Those that lead nowhere are left out,
    /// and so are those that lead back to a folder they are in, as `find -L` does.
    pub(crate) fn read(folder: &Path, shown_as: &str) -> io::Result<Self> {
        let mut found = Self::default();
        found.add(folder, shown_as, &mut Vec::new())?;
        Ok(found)
    }

    /// `inside` are the folders on the way here.
    fn add(&mut self, folder: &Path, shown_as: &str, inside: &mut Vec<PathBuf>) -> io::Result<()> {
        let real = folder.canonicalize()?;
        if inside.contains(&real) {
            return Ok(());
        }
        inside.push(real);
        let mut entries = fs::read_dir(folder)?.collect::<io::Result<Vec<_>>>()?;
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if name == ".git" {
                continue;
            }
            let shown_as = match shown_as {
                "" => name,
                folder => format!("{folder}/{name}"),
            };
            let Ok(about) = fs::metadata(entry.path()) else {
                continue;
            };
            if about.is_dir() {
                self.add(&entry.path(), &shown_as, inside)?;
            } else if let Some(path) = FilePath::parse(&shown_as)
                && about.is_file()
                && about.len() < LARGEST
                && (path.is_quadlet() || path.is_drop_in())
            {
                match String::from_utf8(fs::read(entry.path())?) {
                    Ok(text) => {
                        self.texts.insert(path, text);
                    }
                    Err(_) => self.not_text.push(path),
                }
            }
        }
        inside.pop();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn reads_what_podman_reads() {
        let home = tempfile::tempdir().unwrap();
        let at = |path: &str| home.path().join(path);
        for folder in ["q/web.container.d", "q/.git", "shared"] {
            fs::create_dir_all(at(folder)).unwrap();
        }
        for file in [
            "q/web.container",
            "q/web.container.d/10-a.conf",
            "q/web.container.d/not.container",
            "q/web.env",
            "q/.git/x.container",
            "shared/db.container",
        ] {
            fs::write(at(file), "x").unwrap();
        }
        fs::write(at("q/odd.pod"), [0xff]).unwrap();
        symlink("../shared", at("q/more")).unwrap();
        symlink("..", at("shared/loop")).unwrap();
        symlink("nowhere", at("q/gone.container")).unwrap();
        let found = Quadlets::read(&at("q"), "media").unwrap();
        let paths: Vec<_> = found.texts.keys().map(FilePath::as_str).collect();
        assert_eq!(
            paths,
            [
                "media/more/db.container",
                "media/web.container",
                "media/web.container.d/10-a.conf",
            ]
        );
        let not_text: Vec<_> = found.not_text.iter().map(FilePath::as_str).collect();
        assert_eq!(not_text, ["media/odd.pod"]);
    }
}
