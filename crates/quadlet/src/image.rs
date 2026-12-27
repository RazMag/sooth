//! Which image a container runs, and which line says so.

use std::fmt;

use crate::version::Version;
use crate::{Unit, UnitKind};

/// An image name split into its parts: `ghcr.io/me/app:1.2@sha256:…`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ImageRef {
    pub repository: String,
    pub tag: Option<String>,
    pub digest: Option<String>,
}

impl ImageRef {
    /// `None` if a part is empty.
    pub fn parse(image: &str) -> Option<Self> {
        let (name, digest) = match image.split_once('@') {
            Some((name, digest)) => (name, Some(digest)),
            None => (image, None),
        };
        // A colon before the last slash is a registry's port, not a tag.
        let base = name.rfind('/').map_or(0, |i| i + 1);
        let (repository, tag) = match name[base..].rfind(':') {
            Some(i) => (&name[..base + i], Some(&name[base + i + 1..])),
            None => (name, None),
        };
        let filled = |part: Option<&str>| part.is_none_or(|p| !p.is_empty());
        let has_name = !repository.is_empty() && !repository.ends_with('/');
        (has_name && filled(tag) && filled(digest)).then(|| Self {
            repository: repository.to_string(),
            tag: tag.map(str::to_string),
            digest: digest.map(str::to_string),
        })
    }

    /// The version in the tag, unless a digest pins the image regardless.
    pub fn version(&self) -> Option<Version> {
        match &self.digest {
            Some(_) => None,
            None => Version::parse(self.tag.as_deref()?),
        }
    }

    /// Whether it says which registry it's from. Podman has to look that up for a
    /// short name such as `nginx`, and refuses to update those by itself.
    pub fn is_full(&self) -> bool {
        self.repository
            .split_once('/')
            .is_some_and(|(first, _)| first == "localhost" || first.contains(['.', ':']))
    }

    /// Whether it was made on the machine, so that no registry has it.
    pub fn is_local(&self) -> bool {
        self.repository.starts_with("localhost/")
    }

    /// The full name of a short one, from the names the image has on the machine.
    pub fn full<'a>(&self, names: impl IntoIterator<Item = &'a str>) -> Option<Self> {
        if self.is_full() {
            return Some(self.clone());
        }
        let end = format!("/{}", self.repository);
        let mut names = names.into_iter().filter_map(Self::parse);
        let full = names.find(|name| name.is_full() && name.repository.ends_with(&end))?;
        Some(Self {
            repository: full.repository,
            ..self.clone()
        })
    }

    /// The same image with another tag, and no digest.
    pub fn with_tag(&self, tag: &str) -> Self {
        Self {
            repository: self.repository.clone(),
            tag: Some(tag.to_string()),
            digest: None,
        }
    }
}

impl fmt::Display for ImageRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.repository)?;
        if let Some(tag) = &self.tag {
            write!(f, ":{tag}")?;
        }
        if let Some(digest) = &self.digest {
            write!(f, "@{digest}")?;
        }
        Ok(())
    }
}

/// The `Image=` line that decides what a container runs: its own, or the one
/// in the `.image` quadlet it names. Changing the tag means changing this.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageLine<'a> {
    pub unit: &'a Unit,
    pub value: &'a str,
}

/// Why there is no [`ImageLine`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NoImageLine {
    #[error("it has no Image= line")]
    None,
    #[error("its image is built on the machine")]
    Built,
    #[error("{0} doesn't exist")]
    Missing(String),
    #[error("{0} gives the image another name (ImageTag=)")]
    Renamed(String),
}

pub fn image_line<'a>(container: &'a Unit, all: &'a [Unit]) -> Result<ImageLine<'a>, NoImageLine> {
    let value = container.get("Image").ok_or(NoImageLine::None)?;
    match quadlet_kind(value) {
        None => Ok(ImageLine {
            unit: container,
            value,
        }),
        Some(UnitKind::Build) => Err(NoImageLine::Built),
        Some(_) => {
            let unit = find(value, all).ok_or_else(|| NoImageLine::Missing(value.to_string()))?;
            if unit.get("ImageTag").is_some() {
                return Err(NoImageLine::Renamed(value.to_string()));
            }
            let value = unit.get("Image").ok_or(NoImageLine::None)?;
            Ok(ImageLine { unit, value })
        }
    }
}

/// The image a container runs, by the name podman knows it under. `None` if
/// it can't be told from the files.
pub fn image_name<'a>(container: &'a Unit, all: &'a [Unit]) -> Option<&'a str> {
    let value = container.get("Image")?;
    match quadlet_kind(value) {
        None => Some(value),
        // A build can have several tags; podman runs the first.
        Some(UnitKind::Build) => find(value, all)?.get_all("ImageTag").first().copied(),
        Some(_) => {
            let unit = find(value, all)?;
            unit.get("ImageTag").or_else(|| unit.get("Image"))
        }
    }
}

/// The kind of quadlet an `Image=` value names. `None` for a real image.
pub(crate) fn quadlet_kind(value: &str) -> Option<UnitKind> {
    [UnitKind::Image, UnitKind::Build].into_iter().find(|k| {
        value
            .rsplit_once('.')
            .is_some_and(|(_, e)| e == k.extension())
    })
}

fn find<'a>(name: &str, all: &'a [Unit]) -> Option<&'a Unit> {
    all.iter().find(|u| u.name.as_str() == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::testing::unit;

    #[test]
    fn splits_an_image_name() {
        let parts = |image: &str| {
            let r = ImageRef::parse(image).unwrap();
            assert_eq!(r.to_string(), image);
            (r.repository, r.tag, r.digest)
        };
        assert_eq!(parts("nginx"), ("nginx".into(), None, None));
        assert_eq!(
            parts("nginx:1.25"),
            ("nginx".into(), Some("1.25".into()), None)
        );
        assert_eq!(
            parts("registry:5000/app"),
            ("registry:5000/app".into(), None, None)
        );
        assert_eq!(
            parts("registry:5000/app:2.0@sha256:abc"),
            (
                "registry:5000/app".into(),
                Some("2.0".into()),
                Some("sha256:abc".into())
            )
        );
        for bad in ["", "nginx:", ":1", "a/:1", "nginx@", "a/"] {
            assert_eq!(ImageRef::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_digest_is_not_a_version() {
        let image = ImageRef::parse("app:1.2@sha256:abc").unwrap();
        assert_eq!(image.version(), None);
        assert_eq!(image.with_tag("1.3").to_string(), "app:1.3");
        assert!(image.with_tag("1.3").version().is_some());
    }

    #[test]
    fn short_and_full_names() {
        let image = |name: &str| ImageRef::parse(name).unwrap();
        for full in [
            "docker.io/library/nginx",
            "localhost/a:1",
            "registry:5000/a",
        ] {
            assert!(image(full).is_full(), "{full}");
        }
        for short in ["nginx", "library/nginx:1"] {
            assert!(!image(short).is_full(), "{short}");
        }
        assert!(image("localhost/a").is_local());
        assert!(!image("localhost:5000/a").is_local());

        let names = ["docker.io/me/mynginx:1", "docker.io/library/nginx:1.25"];
        let full = |name: &str| image(name).full(names).map(|i| i.to_string());
        let nginx = Some("docker.io/library/nginx:1".to_string());
        assert_eq!(full("nginx:1"), nginx);
        assert_eq!(full("library/nginx:1"), nginx);
        assert_eq!(full("quay.io/a:1"), Some("quay.io/a:1".to_string()));
        assert_eq!(full("caddy:2"), None);
    }

    #[test]
    fn finds_the_line_and_the_name() {
        let all = [
            unit(
                "nginx.image",
                "[Image]\nImage=docker.io/library/nginx:1.25\n",
            ),
            unit(
                "retag.image",
                "[Image]\nImage=nginx:1.25\nImageTag=mine:1\n",
            ),
            unit(
                "app.build",
                "[Build]\nImageTag=localhost/one\nImageTag=localhost/two\n",
            ),
        ];
        let c = |image: &str| unit("web.container", &format!("[Container]\nImage={image}\n"));

        let own = c("nginx:1.25");
        assert_eq!(
            image_line(&own, &all),
            Ok(ImageLine {
                unit: &own,
                value: "nginx:1.25"
            })
        );
        assert_eq!(image_name(&own, &all), Some("nginx:1.25"));

        let via = c("nginx.image");
        let line = image_line(&via, &all).unwrap();
        assert_eq!(line.unit.name.as_str(), "nginx.image");
        assert_eq!(line.value, "docker.io/library/nginx:1.25");
        assert_eq!(image_name(&via, &all), Some(line.value));

        let retag = c("retag.image");
        assert!(matches!(
            image_line(&retag, &all),
            Err(NoImageLine::Renamed(_))
        ));
        assert_eq!(image_name(&retag, &all), Some("mine:1"));

        let built = c("app.build");
        assert_eq!(image_line(&built, &all), Err(NoImageLine::Built));
        assert_eq!(image_name(&built, &all), Some("localhost/one"));

        let gone = c("gone.image");
        assert!(matches!(
            image_line(&gone, &all),
            Err(NoImageLine::Missing(_))
        ));
        assert_eq!(image_name(&gone, &all), None);
    }
}
