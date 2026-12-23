//! The names a unit goes by: its file, its folder and its service.

use std::fmt;

use crate::UnitKind;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidName {
    #[error("{0:?} is not a quadlet file name")]
    File(String),
    #[error("{0:?} is not a folder inside the quadlet folder")]
    Folder(String),
    #[error("{0:?} can't be used as a name: use letters, digits, '_', '-', '.' and '@'")]
    NewFile(String),
    #[error("{0:?} can't be used as a folder: use letters, digits, '_', '-' and '.'")]
    NewFolder(String),
}

/// The file name of a quadlet, such as `web.container`. Podman requires it to
/// be unique on a machine, whatever folder the file is in.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileName {
    name: String,
    kind: UnitKind,
}

impl FileName {
    /// Accepts whatever podman would load.
    pub fn parse(name: &str) -> Result<Self, InvalidName> {
        let kind = name
            .rsplit_once('.')
            .filter(|(stem, _)| !stem.is_empty())
            .and_then(|(_, ext)| UnitKind::from_extension(ext));
        match kind {
            Some(kind) if !name.contains(|c: char| c == '/' || c.is_control()) => Ok(Self {
                name: name.to_string(),
                kind,
            }),
            _ => Err(InvalidName::File(name.to_string())),
        }
    }

    /// The name for a file sooth creates. Stricter than [`parse`](Self::parse),
    /// to keep names easy to type and to refer to.
    pub fn new(stem: &str, kind: UnitKind) -> Result<Self, InvalidName> {
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '@');
        if stem.is_empty()
            || stem.len() > 200
            || stem.starts_with('.')
            || stem.contains("..")
            || !stem.chars().all(plain)
        {
            return Err(InvalidName::NewFile(stem.to_string()));
        }
        Ok(Self {
            name: format!("{stem}.{}", kind.extension()),
            kind,
        })
    }

    pub fn as_str(&self) -> &str {
        &self.name
    }

    pub fn kind(&self) -> UnitKind {
        self.kind
    }

    /// The name without its extension.
    pub fn stem(&self) -> &str {
        self.name
            .rsplit_once('.')
            .map_or(self.name.as_str(), |(stem, _)| stem)
    }

    /// `web@.container`, which only runs as an instance such as `web@a`.
    pub fn is_template(&self) -> bool {
        self.stem().ends_with('@')
    }
}

impl fmt::Display for FileName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

/// The systemd service a quadlet becomes, such as `data-volume.service`.
/// Ask [`Unit::service`](crate::Unit::service) for it: the file can choose
/// its own.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ServiceName(String);

impl ServiceName {
    /// `base` is the name without `.service`.
    pub(crate) fn new(base: &str) -> Self {
        Self(format!("{base}.service"))
    }

    /// A name as systemd reports it. `None` for other kinds of unit.
    pub fn parse(name: &str) -> Option<Self> {
        let base = name.strip_suffix(".service")?;
        (!base.is_empty()).then(|| Self(name.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The name without `.service`.
    pub fn base(&self) -> &str {
        self.0.strip_suffix(".service").unwrap_or(&self.0)
    }
}

impl fmt::Display for ServiceName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A folder inside the quadlet folder, such as `media/arr`. Empty for the
/// quadlet folder itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FolderPath(String);

impl FolderPath {
    /// Accepts any folder that exists, as long as it stays inside.
    pub fn parse(path: &str) -> Result<Self, InvalidName> {
        let inside = |part: &str| !matches!(part, "" | "." | "..");
        if !path.is_empty() && !path.split('/').all(inside) || path.contains(char::is_control) {
            return Err(InvalidName::Folder(path.to_string()));
        }
        Ok(Self(path.to_string()))
    }

    /// The path for a folder sooth creates. Names ending in `.d` are for
    /// drop-ins: podman loads no quadlets from them.
    pub fn new(path: &str) -> Result<Self, InvalidName> {
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.');
        let usable = |part: &str| {
            !part.is_empty()
                && part.len() <= 64
                && !part.starts_with('.')
                && !part.contains("..")
                && !part.ends_with(".d")
                && part.chars().all(plain)
        };
        if path.is_empty() || (path.len() <= 200 && path.split('/').all(usable)) {
            Ok(Self(path.to_string()))
        } else {
            Err(InvalidName::NewFolder(path.to_string()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    /// Where `file` is, relative to the quadlet folder.
    pub fn join(&self, file: &FileName) -> String {
        if self.is_root() {
            file.to_string()
        } else {
            format!("{self}/{file}")
        }
    }
}

impl fmt::Display for FolderPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_podman_loads() {
        for (name, stem, kind) in [
            ("web.container", "web", UnitKind::Container),
            ("web.api.pod", "web.api", UnitKind::Pod),
            ("with space.volume", "with space", UnitKind::Volume),
            (".hidden.kube", ".hidden", UnitKind::Kube),
        ] {
            let file = FileName::parse(name).unwrap();
            assert_eq!((file.stem(), file.kind()), (stem, kind));
        }
        for name in [
            "",
            "web",
            "web.txt",
            ".container",
            "a/b.container",
            "a\n.pod",
        ] {
            assert!(FileName::parse(name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn templates_are_not_instances() {
        let is_template = |n: &str| FileName::parse(n).unwrap().is_template();
        assert!(is_template("foo@.container"));
        assert!(!is_template("foo@bar.container"));
        assert!(!is_template("foo.container"));
    }

    #[test]
    fn new_file_names_are_strict() {
        for stem in ["myapp", "my-app_1", "web.api", "foo@", "foo@bar"] {
            let file = FileName::new(stem, UnitKind::Build).unwrap();
            assert_eq!(file.as_str(), format!("{stem}.build"));
        }
        let long = "x".repeat(300);
        for stem in [
            "", "../x", "a/b", "a\\b", ".hidden", "a..b", "foo bar", "foo\tbar", &long,
        ] {
            assert!(FileName::new(stem, UnitKind::Build).is_err(), "{stem:?}");
        }
    }

    #[test]
    fn folders_stay_inside() {
        for path in ["", "media", "media/arr", "with space", ".hidden", "env"] {
            assert!(FolderPath::parse(path).is_ok(), "{path:?}");
        }
        for path in [
            "/media",
            "media/",
            "media//arr",
            "..",
            "media/../etc",
            "a\nb",
        ] {
            assert!(FolderPath::parse(path).is_err(), "{path:?}");
            assert!(FolderPath::new(path).is_err(), "{path:?}");
        }
    }

    #[test]
    fn new_folders_are_strict() {
        for path in ["", "media", "media/arr", "infra/db-1/replica.2", "env"] {
            assert!(FolderPath::new(path).is_ok(), "{path:?}");
        }
        let long = "x".repeat(201);
        for path in [
            "a\\b",
            "with space",
            ".hidden",
            "media/@x",
            "web.container.d",
            &long,
        ] {
            assert!(FolderPath::new(path).is_err(), "{path:?}");
        }
    }

    #[test]
    fn folder_and_file_make_a_path() {
        let web = FileName::parse("web.container").unwrap();
        assert_eq!(FolderPath::default().join(&web), "web.container");
        let arr = FolderPath::new("media/arr").unwrap();
        assert_eq!(arr.join(&web), "media/arr/web.container");
    }

    #[test]
    fn service_names_from_systemd() {
        assert_eq!(ServiceName::parse("web.service").unwrap().base(), "web");
        assert_eq!(ServiceName::parse("web.timer"), None);
        assert_eq!(ServiceName::parse(".service"), None);
    }
}
