//! Drop-ins: `*.conf` files that add to quadlets or change them, in folders
//! such as `web.container.d`.

use std::collections::BTreeMap;

use crate::{FileName, QuadletFile, UnitKind};

/// The names of the folders podman looks for a quadlet's drop-ins in, the one
/// that is only about this quadlet first: `web-api.container.d`,
/// `web-.container.d`, `container.d`. Where they are makes no difference.
pub fn folders(quadlet: &FileName) -> Vec<String> {
    let kind = quadlet.kind().extension();
    let (name, instance) = match quadlet.stem().split_once('@') {
        Some((name, instance)) => (name, Some(instance)),
        None => (quadlet.stem(), None),
    };
    let mut out = vec![format!("{kind}.d")];
    for (at, _) in name.match_indices('-') {
        let beginning = &name[..=at];
        out.push(format!("{beginning}.{kind}.d"));
        if instance.is_some() {
            out.push(format!("{beginning}@.{kind}.d"));
        }
    }
    if instance.is_some_and(|i| !i.is_empty()) {
        out.push(format!("{name}@.{kind}.d"));
    }
    out.push(format!("{quadlet}.d"));
    out.reverse();
    out
}

/// Which quadlets a folder is about if it isn't only about one: those of a kind,
/// whose names begin with this. That is empty for all of them.
pub fn common(folder: &str) -> Option<(UnitKind, &str)> {
    let folder = folder.rsplit('/').next()?.strip_suffix(".d")?;
    let (beginning, kind) = folder.rsplit_once('.').unwrap_or(("", folder));
    let whole = beginning.is_empty() || beginning.ends_with('-');
    UnitKind::from_extension(kind)
        .filter(|_| whole)
        .map(|kind| (kind, beginning))
}

/// Those of `all` that apply to a quadlet, in the order podman adds them. They
/// are paths inside the quadlet folder. Of several with one file name only the
/// one from the folder that is most about this quadlet counts, and then the one
/// podman finds first.
pub fn applying<'a>(quadlet: &FileName, all: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let folders = folders(quadlet);
    let mut found: BTreeMap<&str, (usize, Vec<&str>, &str)> = BTreeMap::new();
    for path in all {
        let Some((folder, name)) = path.rsplit_once('/') else {
            continue;
        };
        let (parent, folder) = folder.rsplit_once('/').unwrap_or(("", folder));
        let Some(rank) = folders.iter().position(|f| f == folder) else {
            continue;
        };
        // Podman walks through the folders one by one, so `a/b` is before `a-b`.
        let one = (rank, parent.split('/').collect(), path);
        let best = found.entry(name).or_insert_with(|| one.clone());
        if one < *best {
            *best = one;
        }
    }
    found.into_values().map(|(.., path)| path).collect()
}

impl QuadletFile {
    /// The quadlet as podman reads it: with these drop-ins added, in this
    /// order. Those it can't read are left out, as podman does. This is for
    /// asking, not for writing.
    pub fn with_drop_ins<'a>(&self, all: impl IntoIterator<Item = &'a QuadletFile>) -> Self {
        let mut whole = self.clone();
        for drop_in in all {
            if drop_in.problems().is_empty() {
                whole.append(drop_in);
            }
        }
        whole
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_by_how_much_they_are_about_it() {
        let of = |name: &str| folders(&FileName::parse(name).unwrap());
        assert_eq!(of("web.pod"), ["web.pod.d", "pod.d"]);
        assert_eq!(
            of("a-b.container"),
            ["a-b.container.d", "a-.container.d", "container.d"]
        );
        assert_eq!(
            of("a-b@x-y.container"),
            [
                "a-b@x-y.container.d",
                "a-b@.container.d",
                "a-@.container.d",
                "a-.container.d",
                "container.d"
            ]
        );
        assert_eq!(of("a@.volume"), ["a@.volume.d", "volume.d"]);
    }

    #[test]
    fn folders_about_more_than_one() {
        assert_eq!(common("container.d"), Some((UnitKind::Container, "")));
        assert_eq!(common("m/s/a-b-.pod.d"), Some((UnitKind::Pod, "a-b-")));
        for one in [
            "web.container.d",
            "a@.volume.d",
            "other.d",
            "m/container",
            "",
        ] {
            assert_eq!(common(one), None, "{one}");
        }
    }

    /// The same names as in `tests/podman.rs`.
    #[test]
    fn one_for_each_file_name() {
        let web = FileName::parse("a-b.container").unwrap();
        let all = [
            "container.d/10.conf",
            "m/a-b.container.d/10.conf",
            "m/a-b.container.d/05.conf",
            "m-n/a-b.container.d/20.conf",
            "m/s/a-b.container.d/20.conf",
            "a-.container.d/20.conf",
            "m/b.container.d/30.conf",
            "m/a-b.container.d/more/40.conf",
        ];
        assert_eq!(
            applying(&web, all),
            [
                "m/a-b.container.d/05.conf",
                "m/a-b.container.d/10.conf",
                "m/s/a-b.container.d/20.conf"
            ]
        );
    }

    #[test]
    fn they_add_and_replace() {
        let base = QuadletFile::parse("[Container]\nImage=a\nLabel=x=1 \\");
        let parse = QuadletFile::parse;
        let all = [
            parse("[Container]\nImage=b\nLabel=y=2\n"),
            parse("[Container]\nLabel=\nnonsense\n"),
            parse("[Service]\nRestart=always"),
        ];
        let whole = base.with_drop_ins(&all);
        assert_eq!(whole.get("Container", "Image"), Some("b"));
        assert_eq!(whole.get_all("Container", "Label"), ["x=1 ", "y=2"]);
        assert_eq!(whole.get("Service", "Restart"), Some("always"));
    }
}
