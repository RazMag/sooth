//! What a unit uses, and what uses a unit.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use crate::{FileName, Unit, UnitKind, image};

/// Something a unit refers to that a quadlet can provide.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Reference {
    /// A quadlet by its file name: `Volume=data.volume:/data`. Podman refuses
    /// the unit if that file doesn't exist.
    Quadlet(FileName),
    /// A volume by the name podman has for it: `Volume=systemd-data:/data`.
    Volume(String),
    /// A network by the name podman has for it.
    Network(String),
}

impl Reference {
    pub fn is_to(&self, unit: &Unit) -> bool {
        match self {
            Self::Quadlet(name) => *name == unit.name,
            Self::Volume(name) => {
                unit.kind() == UnitKind::Volume && unit.podman_name().as_deref() == Some(name)
            }
            Self::Network(name) => {
                unit.kind() == UnitKind::Network && unit.podman_name().as_deref() == Some(name)
            }
        }
    }
}

/// Everything `unit` refers to, in the order podman looks at it, without
/// repeats. Host folders, `Network=host` and images from a registry are not
/// references.
pub fn references(unit: &Unit) -> Vec<Reference> {
    use UnitKind::{Build, Container, Kube, Pod, Volume};
    let kind = unit.kind();
    let mut out = Vec::new();
    if matches!(kind, Container | Volume)
        && let Some(value) = unit.get("Image")
    {
        out.extend(image_reference(value));
    }
    if kind == Container
        && let Some(value) = unit.get("Pod")
    {
        out.extend(quadlet(value, UnitKind::Pod));
    }
    if matches!(kind, Container | Pod | Kube | Build) {
        let values = unit.get_all("Network");
        out.extend(values.into_iter().filter_map(network_reference));
    }
    if matches!(kind, Container | Pod | Build) {
        // Without a `:` the value is a path inside the container.
        let values = unit.get_all("Volume");
        let sources = values.iter().filter_map(|v| v.split_once(':'));
        out.extend(sources.filter_map(|(source, _)| volume_reference(source)));
    }
    if kind == Container {
        let values = unit.get_all("Mount");
        out.extend(values.into_iter().filter_map(mount_reference));
    }
    let mut seen = Vec::with_capacity(out.len());
    for r in out {
        if !seen.contains(&r) {
            seen.push(r);
        }
    }
    seen
}

/// The units in `all` that refer to `target`. For a pod, its members.
pub fn users_of<'a>(target: &Unit, all: &'a [Unit]) -> Vec<&'a Unit> {
    all.iter()
        .filter(|u| references(u).iter().any(|r| r.is_to(target)))
        .collect()
}

/// The podman secrets a container uses. A `.build`'s `Secret=` reads a file
/// on the host instead.
pub fn secrets(unit: &Unit) -> BTreeSet<&str> {
    if unit.kind() != UnitKind::Container {
        return BTreeSet::new();
    }
    unit.get_all("Secret")
        .into_iter()
        .map(|v| v.split(',').next().unwrap_or(v).trim())
        .filter(|name| !name.is_empty())
        .collect()
}

/// The `${NAME}` variables systemd puts into the commands it runs for the unit,
/// except those the file sets itself in `[Service] Environment=`.
pub fn variables(unit: &Unit) -> BTreeSet<&str> {
    variables_where(unit, |_| true)
}

/// Those of the [`variables`] that are empty if the machine doesn't have them.
/// Nobody can say that of the commands in `[Service]`, for which systemd sets
/// more by itself, such as `MAINPID`, nor of anything if there are files with
/// more variables.
pub fn needed_variables(unit: &Unit) -> BTreeSet<&str> {
    let more = !unit.file.get_all("Service", "EnvironmentFile").is_empty();
    variables_where(unit, |section| section != "Service" && !more)
}

/// A value from the unit's own section with the machine's variables filled in.
/// `None` if one has no value, or nobody can say which: see
/// [`needed_variables`].
pub fn filled_in<'a>(
    unit: &Unit,
    value: &'a str,
    machine: &BTreeMap<String, String>,
) -> Option<Cow<'a, str>> {
    let names = variables_in(value);
    if names.is_empty() {
        return Some(value.into());
    }
    let known = needed_variables(unit);
    let mut out = value.to_string();
    for name in names {
        let new = machine.get(name).filter(|_| known.contains(name))?;
        out = out.replace(&format!("${{{name}}}"), new);
    }
    Some(out.into())
}

fn variables_where(unit: &Unit, wanted: impl Fn(&str) -> bool) -> BTreeSet<&str> {
    let own: BTreeSet<&str> = unit
        .file
        .get_all("Service", "Environment")
        .into_iter()
        .flat_map(str::split_whitespace)
        .filter_map(|word| word.trim_start_matches(['"', '\'']).split_once('='))
        .map(|(name, _)| name)
        .collect();
    unit.file
        .entries()
        // Everywhere else systemd leaves them as they are.
        .filter(|e| match e.section {
            "Unit" | "Install" | "Quadlet" => false,
            "Service" => e.key.starts_with("Exec"),
            _ => true,
        })
        .filter(|e| wanted(e.section))
        .flat_map(|e| variables_in(e.value))
        .filter(|name| !own.contains(name))
        .collect()
}

/// A letter or `_`, then letters, digits and `_`.
pub fn is_variable_name(name: &str) -> bool {
    !name.starts_with(|c: char| c.is_ascii_digit())
        && !name.is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Every `${NAME}` in `value`. `$$` is a plain `$`.
fn variables_in(value: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = value;
    while let Some(i) = rest.find('$') {
        rest = &rest[i + 1..];
        if let Some(after) = rest.strip_prefix('$') {
            rest = after;
        } else if let Some((name, after)) = rest.strip_prefix('{').and_then(|r| r.split_once('}')) {
            if is_variable_name(name) {
                out.push(name);
            }
            rest = after;
        }
    }
    out
}

fn quadlet(name: &str, kind: UnitKind) -> Option<Reference> {
    let name = FileName::parse(name).ok()?;
    (name.kind() == kind).then_some(Reference::Quadlet(name))
}

fn image_reference(value: &str) -> Option<Reference> {
    quadlet(value, image::quadlet_kind(value)?)
}

/// The volumes it uses, by the names podman has for them. For a `.volume` it's the one it
/// makes. Those whose name only systemd knows are left out.
pub fn volumes(unit: &Unit, all: &[Unit]) -> Vec<String> {
    if unit.kind() == UnitKind::Volume {
        return unit.podman_name().into_iter().collect();
    }
    let mut names = Vec::new();
    for reference in references(unit) {
        let name = match reference {
            Reference::Volume(name) => Some(name),
            Reference::Quadlet(file) if file.kind() == UnitKind::Volume => {
                let made = all.iter().find(|unit| unit.name == file);
                made.and_then(Unit::podman_name)
            }
            _ => None,
        };
        names.extend(name.filter(|name| !names.contains(name)));
    }
    names
}

fn volume_reference(source: &str) -> Option<Reference> {
    // Host paths, and names only systemd can fill in.
    if source.is_empty() || source.starts_with(['/', '.', '~', '%', '$']) {
        return None;
    }
    quadlet(source, UnitKind::Volume).or_else(|| Some(Reference::Volume(source.to_string())))
}

fn network_reference(value: &str) -> Option<Reference> {
    let name = value.split(':').next().unwrap_or(value);
    let mode = matches!(
        name,
        "" | "bridge" | "container" | "host" | "none" | "ns" | "pasta" | "private" | "slirp4netns"
    );
    if mode || name.starts_with(['%', '$']) {
        return None;
    }
    quadlet(name, UnitKind::Network)
        // Joins that container's network.
        .or_else(|| quadlet(name, UnitKind::Container))
        .or_else(|| Some(Reference::Network(name.to_string())))
}

/// `type=volume,source=data.volume,destination=/data`
fn mount_reference(value: &str) -> Option<Reference> {
    let field = |names: &[&str]| {
        value
            .split(',')
            .filter_map(|f| f.split_once('='))
            .find(|(k, _)| names.contains(k))
            .map(|(_, v)| v)
    };
    let source = field(&["source", "src"])?;
    match field(&["type"]).unwrap_or("volume") {
        "volume" => volume_reference(source),
        "image" => image_reference(source),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::testing::unit;

    fn users(target: &str, all: &[Unit]) -> Vec<String> {
        let target = all.iter().find(|u| u.name.as_str() == target).unwrap();
        users_of(target, all)
            .iter()
            .map(|u| u.name.to_string())
            .collect()
    }

    #[test]
    fn a_volume_is_used_by_file_name_or_podman_name() {
        let all = [
            unit("data.volume", ""),
            unit("own.volume", "[Volume]\nVolumeName=shared\n"),
            unit(
                "web.container",
                "[Container]\nVolume=data.volume:/var/www:Z\n",
            ),
            unit("db.container", "[Container]\nVolume=systemd-data:/data\n"),
            unit("cache.container", "[Container]\nVolume=/host/data:/data\n"),
            unit("path.container", "[Container]\nVolume=data.volume\n"),
            unit(
                "reset.container",
                "[Container]\nVolume=data.volume:/x\nVolume=\n",
            ),
            unit(
                "mount.container",
                "[Container]\nMount=type=volume,src=data.volume,dst=/m\n",
            ),
            unit(
                "untyped.container",
                "[Container]\nMount=source=data.volume,destination=/m\n",
            ),
            unit(
                "bind.container",
                "[Container]\nMount=type=bind,source=data.volume,destination=/m\n",
            ),
            unit(
                "all.pod",
                "[Pod]\nVolume=data.volume:/p\nVolume=shared:/s\n",
            ),
            unit("app.build", "[Build]\nVolume=data.volume:/c\n"),
            unit("not-own.container", "[Container]\nVolume=systemd-own:/s\n"),
        ];
        assert_eq!(
            users("data.volume", &all),
            [
                "web.container",
                "db.container",
                "mount.container",
                "untyped.container",
                "all.pod",
                "app.build"
            ]
        );
        assert_eq!(users("own.volume", &all), ["all.pod"]);
    }

    #[test]
    fn volumes_by_the_name_podman_has_for_them() {
        let all = [
            unit("data.volume", ""),
            unit("own.volume", "[Volume]\nVolumeName=shared\n"),
            unit("odd.volume", "[Volume]\nVolumeName=%u\n"),
            unit(
                "web.container",
                "[Container]\nVolume=own.volume:/a\nVolume=shared:/b\nVolume=/host:/c\nVolume=odd.volume:/d\nVolume=gone.volume:/e\nMount=type=volume,src=data.volume,dst=/f\nNetwork=x.network\n",
            ),
        ];
        assert_eq!(volumes(&all[3], &all), ["shared", "systemd-data"]);
        assert_eq!(volumes(&all[1], &all), ["shared"]);
        assert!(volumes(&all[2], &all).is_empty());
    }

    #[test]
    fn a_network_is_used_by_every_kind_that_can() {
        let all = [
            unit("front.network", ""),
            unit(
                "web.container",
                "[Container]\nNetwork=front.network:alias=web\n",
            ),
            unit("api.pod", "[Pod]\nNetwork=systemd-front\n"),
            unit("k.kube", "[Kube]\nNetwork=front.network\n"),
            unit("app.build", "[Build]\nNetwork=front.network\n"),
            unit("host.container", "[Container]\nNetwork=host\n"),
            unit("join.container", "[Container]\nNetwork=web.container\n"),
        ];
        assert_eq!(
            users("front.network", &all),
            ["web.container", "api.pod", "k.kube", "app.build"]
        );
        assert_eq!(users("web.container", &all), ["join.container"]);
        assert!(references(&all[5]).is_empty());
    }

    #[test]
    fn images_builds_and_pods() {
        let all = [
            unit("base.image", ""),
            unit("app.build", ""),
            unit("web.pod", ""),
            unit("other.pod", ""),
            unit(
                "a.container",
                "[Container]\nImage=base.image\nPod=web.pod\n",
            ),
            unit(
                "b.container",
                "[Container]\nImage=app.build\nPod=other.pod\nPod=web.pod\n",
            ),
            unit(
                "c.container",
                "[Container]\nImage=docker.io/base\nMount=type=image,source=base.image,destination=/i\n",
            ),
            unit("v.volume", "[Volume]\nDriver=image\nImage=base.image\n"),
        ];
        assert_eq!(
            users("base.image", &all),
            ["a.container", "c.container", "v.volume"]
        );
        assert_eq!(users("app.build", &all), ["b.container"]);
        assert_eq!(users("web.pod", &all), ["a.container", "b.container"]);
        assert!(users("other.pod", &all).is_empty());
    }

    #[test]
    fn a_reference_to_a_missing_quadlet_is_kept() {
        let u = unit(
            "a.container",
            "[Container]\nVolume=gone.volume:/a\nVolume=gone.volume:/b\n",
        );
        let gone = FileName::parse("gone.volume").unwrap();
        assert_eq!(references(&u), [Reference::Quadlet(gone)]);
    }

    #[test]
    fn secrets_are_the_first_field() {
        let text = "[Container]\nSecret=db-pass,type=env,target=DB_PASSWORD\nSecret=tls-key\nSecret=db-pass ,type=mount\nEnvironment=A=b\n";
        let u = unit("web.container", text);
        assert_eq!(secrets(&u), BTreeSet::from(["db-pass", "tls-key"]));
        let b = unit("app.build", "[Build]\nSecret=id=token,src=/run/token\n");
        assert!(secrets(&b).is_empty());
    }

    #[test]
    fn variables_from_every_section() {
        let u = unit(
            "web.container",
            "[Container]\nImage=ghcr.io/x/${IMAGE_TAG}\nVolume=${DATA_DIR}/a:/a\nExec=echo $${NOT_A_REF} ${bad-name} $ ${UNTERMINATED\nLabel=x=${DATA_DIR}\n[Service]\nEnvironment=\"IMAGE_TAG=latest\" OTHER=1\nExecStartPre=/bin/true ${PRE_VAR}\nSlice=${NO}\n[Unit]\nDescription=${NO}\n",
        );
        assert_eq!(variables(&u), BTreeSet::from(["DATA_DIR", "PRE_VAR"]));
        assert_eq!(needed_variables(&u), BTreeSet::from(["DATA_DIR"]));
        let text = "[Container]\nImage=x:${TAG}\n[Service]\nEnvironmentFile=/x\n";
        let u = unit("web.container", text);
        assert_eq!(variables(&u), BTreeSet::from(["TAG"]));
        assert!(needed_variables(&u).is_empty());
    }
}
