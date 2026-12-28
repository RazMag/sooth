//! What a new commit means for the services: which to stop, restart and start.
//!
//! This goes by what podman makes of the files before and after, not by the files
//! themselves. So a comment restarts nothing, and a drop-in for many quadlets
//! restarts them all.

use std::collections::BTreeSet;

use host::check::Check;
use quadlet::{ServiceName, UnitKind};
use serde::{Deserialize, Serialize};

/// Saved while it's being carried out, so that it can be finished if that is
/// interrupted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Plan {
    pub(crate) commit: String,
    /// The commit the files are from until then.
    pub(crate) before: Option<String>,
    /// Where the link leads until then.
    pub(crate) link_before: Option<String>,
    /// Pods come first in all of these, because members come and go with them.
    pub(crate) stop: Vec<Work>,
    pub(crate) restart: Vec<Work>,
    pub(crate) start: Vec<Work>,
    /// All services that are new or different, whatever their kind.
    pub(crate) load: Vec<Name>,
    pub(crate) reload: bool,
    /// Whether what was edited on the machine goes to git's stash.
    pub(crate) stash: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Work {
    pub(crate) name: Name,
    /// The pod that starts it.
    pub(crate) pod: Option<Name>,
    pub(crate) oneshot: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub(crate) struct Name(pub(crate) ServiceName);

impl TryFrom<String> for Name {
    type Error = &'static str;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        ServiceName::parse(&name)
            .map(Self)
            .ok_or("not the name of a service")
    }
}

impl From<Name> for String {
    fn from(name: Name) -> Self {
        name.0.to_string()
    }
}

impl Plan {
    /// `files` are the changed files, as [`places`] gives them.
    pub(crate) fn new(check: &Check, files: &[String]) -> Self {
        let naming = check.naming(files);
        let is_known = |service: &&ServiceName| check.before.contains_key(*service);
        let different: BTreeSet<_> = check
            .changed
            .iter()
            .chain(naming.iter().filter(is_known))
            .collect();
        let new = check.generated.keys().filter(|s| !is_known(s));
        let new: Vec<_> = new.collect();
        let load = different.iter().chain(&new);
        Self {
            load: load.map(|service| Name((*service).clone())).collect(),
            stop: work(check, check.lost.iter()),
            restart: work(check, different.into_iter()),
            start: work(check, new.into_iter()),
            ..Self::default()
        }
    }
}

/// Only what stays up is stopped or started. A volume, a network or an image isn't
/// made anew by restarting its service, and stopping it could lose data.
fn work<'a>(check: &Check, services: impl Iterator<Item = &'a ServiceName>) -> Vec<Work> {
    let kind = |service: &ServiceName| {
        let quadlet = check.quadlet(service)?;
        (!quadlet.is_template()).then(|| quadlet.kind())
    };
    let services = services.filter_map(|service| Some((kind(service)?, service)));
    let (pods, others): (Vec<_>, Vec<_>) = services
        .filter(|(kind, _)| matches!(kind, UnitKind::Container | UnitKind::Pod | UnitKind::Kube))
        .partition(|(kind, _)| *kind == UnitKind::Pod);
    let all = pods.into_iter().chain(others);
    all.map(|(_, service)| Work {
        name: Name(service.clone()),
        pod: check.pod_of(service).map(Name),
        oneshot: check.is_oneshot(service),
    })
    .collect()
}

/// Under which paths a service can name these files of the repository, or a folder
/// they are in, if `path` in the repository is shown at `shown_at`.
pub(crate) fn places(files: &[String], path: &str, shown_at: &str) -> Vec<String> {
    let path: Vec<_> = path.split('/').filter(|part| !part.is_empty()).collect();
    let base: Vec<_> = shown_at
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    let mut out = BTreeSet::new();
    for file in files {
        let file: Vec<_> = file.split('/').collect();
        for end in 0..=file.len() {
            let named = &file[..end];
            let same = path.iter().zip(named).take_while(|(a, b)| a == b).count();
            // What is around the folder isn't only the repository's.
            if same == named.len() && same < path.len() {
                continue;
            }
            let Some(up) = base.len().checked_sub(path.len() - same) else {
                continue;
            };
            let parts = base[..up].iter().chain(&named[same..]);
            out.insert(parts.map(|part| format!("/{part}")).collect());
        }
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_files_are_named() {
        let files = |all: &[&str]| all.iter().map(|f| f.to_string()).collect::<Vec<_>>();
        assert_eq!(
            places(&files(&["conf/a.env", "b.env"]), "", "/q/media"),
            [
                "/q/media",
                "/q/media/b.env",
                "/q/media/conf",
                "/q/media/conf/a.env"
            ]
        );
        assert_eq!(
            places(&files(&["nas/media/a.env"]), "nas/media", "/h/q/media"),
            ["/h/q/media", "/h/q/media/a.env"]
        );
        // Named as `../../shared/a.env`.
        assert_eq!(
            places(&files(&["shared/a.env"]), "nas/media", "/h/q/media"),
            ["/h/shared", "/h/shared/a.env"]
        );
        assert_eq!(places(&files(&["a"]), "x/y/z", "/q"), [""; 0]);
    }
}
