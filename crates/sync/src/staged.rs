//! Reading quadlets from a folder.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use host::files::FilePath;

/// The quadlets and drop-ins in a folder, by their paths in the quadlet folder.
#[derive(Debug, Default)]
pub(crate) struct Quadlets {
    pub(crate) texts: BTreeMap<FilePath, String>,
    pub(crate) not_text: Vec<FilePath>,
}

/// Nothing larger is a quadlet, as for the rest of sooth.
const LARGEST: u64 = 1024 * 1024;

/// A link can lead to a folder it is in itself.
const DEEPEST: usize = 20;

impl Quadlets {
    /// Links are followed, because podman does. Those that lead nowhere are left out.
    pub(crate) fn read(folder: &Path, shown_as: &str) -> io::Result<Self> {
        let mut found = Self::default();
        found.add(folder, shown_as, 0)?;
        Ok(found)
    }

    fn add(&mut self, folder: &Path, shown_as: &str, depth: usize) -> io::Result<()> {
        if depth > DEEPEST {
            return Ok(());
        }
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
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
                self.add(&entry.path(), &shown_as, depth + 1)?;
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
        let mut paths: Vec<_> = found.texts.keys().map(FilePath::as_str).collect();
        paths.retain(|path| !path.contains("loop"));
        assert_eq!(
            paths,
            [
                "media/more/db.container",
                "media/web.container",
                "media/web.container.d/10-a.conf",
            ]
        );
        assert_eq!(found.not_text[0].as_str(), "media/odd.pod");
    }
}
