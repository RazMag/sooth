//! What an image says about itself, as far as that can be relied on.

use host::updates::RunningImage;
use quadlet::Unit;
use quadlet::image::ImageRef;
use quadlet::version::agrees;

use crate::types::{HealthCheck, ImagePage};

const VERSION: &str = "org.opencontainers.image.version";
const NAME: &str = "org.opencontainers.image.ref.name";
const PAGES: [&str; 2] = [
    "org.opencontainers.image.source",
    "org.opencontainers.image.url",
];

/// The version in the image's labels. `None` if there is none, or if it's more likely
/// that of the image it was built on: labels are handed down.
pub(crate) fn version(image: &RunningImage) -> Option<&str> {
    let version = image.labels.get(VERSION)?.trim();
    let name = ImageRef::parse(&image.name)?;
    let fits = name.tag.as_deref().and_then(|tag| agrees(tag, version));
    let is_its_own = fits.unwrap_or_else(|| !is_handed_down(image, &name));
    (is_its_own && !version.is_empty() && version.len() <= 60).then_some(version)
}

/// Whether the labels name another image.
fn is_handed_down(image: &RunningImage, name: &ImageRef) -> bool {
    let last = |path: &str| path.rsplit('/').next().unwrap_or_default().to_string();
    let Some(said) = image.labels.get(NAME).and_then(|n| ImageRef::parse(n)) else {
        return false;
    };
    last(&said.repository) != last(&name.repository)
}

/// Where to read about new versions of an image.
pub(crate) fn page(image: &ImageRef, running: Option<&RunningImage>) -> Option<ImagePage> {
    let labels = running
        .filter(|running| !is_handed_down(running, image))
        .map(|running| &running.labels);
    let releases = labels.and_then(|labels| {
        let mut pages = PAGES.iter().filter_map(|label| labels.get(*label));
        pages.find_map(|page| releases(page))
    });
    if let Some(url) = releases {
        return Some(ImagePage {
            url,
            releases: true,
        });
    }
    let url = registry_page(&image.repository)?;
    Some(ImagePage {
        url,
        releases: false,
    })
}

/// Only for sites where it's known how their addresses are made. What a label says goes
/// into a link, so nothing else of it is used.
fn releases(source: &str) -> Option<String> {
    let mut parts = source.trim().strip_prefix("https://")?.split('/');
    let (site, owner, name) = (parts.next()?, parts.next()?, parts.next()?);
    let below = match site {
        "github.com" | "codeberg.org" => "releases",
        "gitlab.com" => "-/releases",
        _ => return None,
    };
    let name = name.trim_end_matches(".git");
    (is_name(owner) && is_name(name)).then(|| format!("https://{site}/{owner}/{name}/{below}"))
}

fn registry_page(repository: &str) -> Option<String> {
    let (registry, path) = repository.split_once('/')?;
    if !path.split('/').all(is_name) {
        return None;
    }
    Some(match (registry, path.split_once('/')) {
        ("docker.io", Some(("library", name))) => format!("https://hub.docker.com/_/{name}"),
        ("docker.io", Some(_)) => format!("https://hub.docker.com/r/{path}"),
        ("quay.io", _) => format!("https://quay.io/repository/{path}"),
        ("ghcr.io", _) => format!("https://ghcr.io/{path}"),
        _ => return None,
    })
}

fn is_name(part: &str) -> bool {
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    !part.is_empty() && !part.starts_with('.') && part.chars().all(allowed)
}

/// Whether podman would notice that a new image starts but doesn't work. `None` if the
/// image isn't known, which can have a check too.
pub(crate) fn health(container: &Unit, image: Option<&RunningImage>) -> Option<HealthCheck> {
    let notify = container.get("Notify");
    // The app says by itself when it's ready.
    if notify.is_some_and(|n| ["yes", "true", "1", "on"].contains(&n)) {
        return Some(HealthCheck::Waits);
    }
    let has_check = match container.get("HealthCmd") {
        Some("none") => false,
        Some(_) => true,
        None => image?.has_check,
    };
    Some(match (has_check, notify) {
        (false, _) => HealthCheck::None,
        (true, Some("healthy")) => HealthCheck::Waits,
        (true, _) => HealthCheck::Ignored,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use quadlet::{FileName, FolderPath, QuadletFile};

    use super::*;

    fn image(name: &str, labels: &[(&str, &str)]) -> RunningImage {
        let labels = labels
            .iter()
            .map(|(key, value)| (format!("org.opencontainers.image.{key}"), value.to_string()));
        RunningImage {
            name: name.to_string(),
            labels: BTreeMap::from_iter(labels),
            ..RunningImage::default()
        }
    }

    #[test]
    fn a_version_only_if_it_is_its_own() {
        let said =
            |name: &str, labels: &[(&str, &str)]| version(&image(name, labels)).map(str::to_string);
        let is = |version: &str| Some(version.to_string());
        assert_eq!(
            said("docker.io/library/caddy:2", &[("version", "v2.11.9")]),
            is("v2.11.9")
        );
        assert_eq!(said("quay.io/a:latest", &[("version", "3.1")]), is("3.1"));
        // Both are what they are built on.
        assert_eq!(said("quay.io/a:2", &[("version", "24.04")]), None);
        let ubuntu = [("version", "24.04"), ("ref.name", "ubuntu")];
        assert_eq!(said("quay.io/a:latest", &ubuntu), None);
        assert_eq!(
            said("docker.io/library/ubuntu:latest", &ubuntu),
            is("24.04")
        );
        assert_eq!(said("quay.io/a:latest", &[]), None);
    }

    #[test]
    fn where_to_read_about_it() {
        let found = |name: &str, labels: &[(&str, &str)]| {
            let running = image(name, labels);
            let page = page(&ImageRef::parse(name).unwrap(), Some(&running));
            page.map(|page| (page.url, page.releases))
        };
        let is = |url: &str, releases| Some((url.to_string(), releases));
        assert_eq!(
            found("quay.io/a/b:1", &[("source", "https://github.com/a/b.git")]),
            is("https://github.com/a/b/releases", true)
        );
        assert_eq!(
            found(
                "quay.io/a/b:1",
                &[
                    ("source", "https://example.org/a/b"),
                    ("url", "https://gitlab.com/a/b/tree/main")
                ]
            ),
            is("https://gitlab.com/a/b/-/releases", true)
        );
        for odd in [
            "javascript:alert(1)//github.com/a/b",
            "http://github.com/a/b",
            "https://github.com/a/b?c=\"",
            "https://github.com/a",
            "https://github.com.example.org/a/b",
        ] {
            assert_eq!(
                found("docker.io/library/postgres:16", &[("source", odd)]),
                is("https://hub.docker.com/_/postgres", false),
                "{odd}"
            );
        }
        assert_eq!(
            found("docker.io/a/b:1", &[]),
            is("https://hub.docker.com/r/a/b", false)
        );
        assert_eq!(found("registry.example.org/a/b:1", &[]), None);
    }

    #[test]
    fn what_podman_notices() {
        let check = |lines: &str, in_image: Option<bool>| {
            let unit = Unit {
                name: FileName::parse("a.container").unwrap(),
                folder: FolderPath::parse("").unwrap(),
                file: QuadletFile::parse(&format!("[Container]\n{lines}")),
            };
            let image = in_image.map(|has_check| RunningImage {
                has_check,
                ..RunningImage::default()
            });
            health(&unit, image.as_ref())
        };
        assert_eq!(check("", None), None);
        assert_eq!(check("", Some(false)), Some(HealthCheck::None));
        assert_eq!(check("", Some(true)), Some(HealthCheck::Ignored));
        assert_eq!(check("HealthCmd=x\n", None), Some(HealthCheck::Ignored));
        assert_eq!(
            check("HealthCmd=none\n", Some(true)),
            Some(HealthCheck::None)
        );
        assert_eq!(
            check("Notify=healthy\n", Some(true)),
            Some(HealthCheck::Waits)
        );
        assert_eq!(check("Notify=true\n", None), Some(HealthCheck::Waits));
    }
}
