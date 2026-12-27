//! What quadlets get from the machine besides their files: podman's secrets and
//! registry logins, and the variables of systemd.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use quadlet::ports::Port;
use quadlet::{Unit, refs};
use serde::Deserialize;

use crate::{Cmd, Error, Result, Transport, environment};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Supplies {
    /// By name.
    pub secrets: Vec<Secret>,
    /// By name. Those that podman made for one container only, and that go with it,
    /// aren't in here.
    pub volumes: Vec<Volume>,
    /// Why nobody knows which of these there are, or what was last known of it.
    pub problem: Option<String>,
    pub logins: Vec<Login>,
    /// Those someone has set for this user, and all others that quadlets use, as
    /// far as they have a value.
    pub variables: Vec<Variable>,
}

/// A podman secret, without its value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Secret {
    pub name: String,
    /// When it got its value, in the form of RFC 3339.
    pub changed: String,
    driver: String,
    labels: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    pub name: String,
    pub driver: String,
}

/// Where podman can log in by itself, without the password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Login {
    /// A host, or a host and the beginning of a path.
    pub registry: String,
    /// `None` if podman can't say.
    pub user: Option<String>,
    /// Whether it's only known until the machine restarts. That is where `podman
    /// login` puts it by itself. Podman looks there first.
    pub session: bool,
    /// Whether it's kept.
    pub saved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    /// What systemd gives to services now. `None` if it hasn't read the file.
    pub value: Option<String>,
    /// The file in `environment.d` that decides. `None` if it comes from
    /// somewhere else.
    pub file: Option<String>,
}

impl Variable {
    /// Whether it's in the file sooth writes.
    pub fn is_ours(&self) -> bool {
        self.file.as_deref() == Some(environment::FILE)
    }
}

/// What the machine said. [`Supplies`] also depend on the quadlets.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Reading {
    /// Podman's list of secrets, and on the next line its folder of volumes. Asked for only
    /// once, because that is slow.
    store: String,
    stamp: Vec<u8>,
    pub(crate) environment: BTreeMap<String, String>,
    /// The names each of its files sets, in the order systemd reads them.
    files: Vec<(String, BTreeSet<String>)>,
    secrets: Vec<Secret>,
    volumes: Vec<Volume>,
    pub(crate) problem: Option<String>,
    logins: Vec<Login>,
    /// The images that were asked for their ports.
    images: BTreeSet<String>,
    /// What those of them that are there said.
    pub(crate) exposed: BTreeMap<String, Vec<Port>>,
}

impl Reading {
    pub(crate) fn supplies<'a>(&'a self, units: impl Iterator<Item = &'a Unit>) -> Supplies {
        let used = units.flat_map(refs::variables);
        let used = used.filter(|name| self.environment.contains_key(*name));
        let set = self.files.iter().flat_map(|(_, names)| names);
        let all: BTreeSet<&str> = set.map(String::as_str).chain(used).collect();
        let variables = all.into_iter().map(|name| {
            let mut files = self.files.iter().rev();
            let file = files.find(|(_, names)| names.contains(name));
            Variable {
                name: name.to_string(),
                value: self.environment.get(name).cloned(),
                file: file.map(|(file, _)| file.clone()),
            }
        });
        Supplies {
            variables: variables.collect(),
            secrets: self.secrets.clone(),
            volumes: self.volumes.clone(),
            problem: self.problem.clone(),
            logins: self.logins.clone(),
        }
    }
}

/// `$store` comes in as the first argument. `stamp` says when something was
/// last changed.
const PRELUDE: &str = r#"
c=${XDG_CONFIG_HOME:-$HOME/.config}
saved=$c/containers/auth.json session=$XDG_RUNTIME_DIR/containers/auth.json e=$c/environment.d
nl='
'
stamp() { stat -L -c '%n %i %s %y' -- "${store%%"$nl"*}" "${store#*"$nl"}" "${store%/secrets/*}"/*-images/images.json "$saved" "$session" "$e" "$e"/*.conf 2>/dev/null; }
"#;

/// A registry's answer can take a while. Less than the browser waits for ours.
const LOGIN: Duration = Duration::from_secs(40);

fn script(what: &str, script: &str) -> Cmd {
    Cmd::script(what, &format!("{PRELUDE}{script}"))
}

impl Transport {
    /// What there is, or `None` if it's as it was the `last` time.
    pub(crate) async fn supplies(
        &self,
        environment: BTreeMap<String, String>,
        images: BTreeSet<String>,
        last: Option<&Reading>,
    ) -> Result<Option<Reading>> {
        let store = last.map_or("", |last| last.store.as_str());
        if let Some(last) = last.filter(|last| last.problem.is_none() && last.images == images) {
            let look = script("looking for changes", "store=$1\nstamp\nexit 0").arg(store);
            if self.run(look).await?.stdout == last.stamp {
                let new = environment != last.environment;
                return Ok(new.then(|| Reading {
                    environment,
                    ..last.clone()
                }));
            }
        }
        // The stamp comes first: a change in between makes it look old. What is
        // in the logins besides their names stays there.
        let read = r#"
store=$1 ids= volumes= problem=
hide() {
  sed -E 's/"(auth|password|identitytoken|registrytoken)"[[:space:]]*:[[:space:]]*"([^"\\]|\\.)*"/"\1":""/g' "$1" 2>/dev/null
}
if ! command -v podman >/dev/null; then problem='podman is missing on this machine'
elif [ -z "$store" ]; then store=$(podman info --format '{{.Store.GraphRoot}}/secrets/secrets.json{{"\n"}}{{.Store.VolumePath}}' 2>/dev/null)
fi
printf '%s\0' "$store"
stamp
printf '\0'
if [ -z "$problem" ] && ! ids=$(podman secret ls -q 2>/dev/null); then
  ids= problem=$(podman secret ls -q 2>&1 >/dev/null)
  problem=${problem:-podman secret ls failed}
fi
if [ -z "$problem" ] && ! volumes=$(podman volume ls --format json 2>/dev/null); then
  volumes= problem=$(podman volume ls 2>&1 >/dev/null)
  problem=${problem:-podman volume ls failed}
fi
printf '%s\0' "$problem"
# One may be gone already. The others are listed all the same.
[ -z "$ids" ] || podman secret inspect $ids 2>/dev/null
printf '\0%s\0' "$volumes"
hide "$saved"; printf '\0'
hide "$session"; printf '\0'
for f in "$e"/*.conf; do
  [ -f "$f" ] && printf '%s\0' "${f##*/}" && tr -d '\0' < "$f" && printf '\0'
done
exit 0
"#;
        let what = "looking at secrets and logins";
        let out = self.run(script(what, read).arg(store)).await?.stdout;
        let mut parts = out.split(|b| *b == 0);
        let mut next = || parts.next().ok_or_else(|| unexpected("it's cut off"));
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        let (store, stamp) = (text(next()?), next()?.to_vec());
        let problem = Some(text(next()?)).filter(|p| !p.is_empty());
        let secrets = read_secrets(next()?).map_err(|e| unexpected(&e.to_string()))?;
        let volumes = read_volumes(next()?).map_err(|e| unexpected(&e.to_string()))?;
        let (saved, session) = (registries(next()?), registries(next()?));
        let mut files = Vec::new();
        while let (Some(name), Some(content)) = (parts.next(), parts.next()) {
            let content = text(content);
            let names = environment::names(&content).map(str::to_string);
            files.push((text(name), names.collect()));
        }
        let ask: Vec<&str> = images.iter().map(String::as_str).collect();
        let exposed = match ask.is_empty() || problem.is_some() {
            true => BTreeMap::new(),
            false => self.exposed_ports(&ask).await?,
        };
        Ok(Some(Reading {
            store,
            stamp,
            environment,
            files,
            secrets,
            volumes,
            problem,
            logins: self.logins(saved, session).await?,
            images,
            exposed,
        }))
    }

    async fn logins(
        &self,
        saved: BTreeSet<String>,
        session: BTreeSet<String>,
    ) -> Result<Vec<Login>> {
        let all: BTreeSet<_> = saved.union(&session).collect();
        if all.is_empty() {
            return Ok(Vec::new());
        }
        // The one podman would take.
        let ask = r#"
while [ $# -gt 0 ]; do
  case $1 in session) f=$session ;; *) f=$saved ;; esac
  printf '%s\0' "$(podman login --get-login --authfile "$f" -- "$2" 2>/dev/null)"
  shift 2
done
"#;
        let mut cmd = script("podman login", ask);
        for registry in &all {
            let place = match session.contains(*registry) {
                true => "session",
                false => "saved",
            };
            cmd = cmd.arg(place).arg(*registry);
        }
        let users = self.run(cmd).await?.text();
        let users = users.split('\0').map(|user| user.trim().to_string());
        let logins = all.iter().zip(users).map(|(registry, user)| Login {
            registry: registry.to_string(),
            user: Some(user).filter(|user| !user.is_empty()),
            session: session.contains(*registry),
            saved: saved.contains(*registry),
        });
        Ok(logins.collect())
    }

    /// The folder `environment.d`.
    pub(crate) async fn environment_folder(&self) -> Result<String> {
        let cmd = script("looking for environment.d", "printf %s \"$e\"");
        Ok(self.run(cmd).await?.text())
    }

    /// Makes a secret, or gives the `old` one another value.
    pub(crate) async fn set_secret(
        &self,
        name: &str,
        value: &str,
        old: Option<&Secret>,
    ) -> Result<()> {
        let create = r#"
name=$1 value=$2
shift 2
printf %s "$value" | podman secret create "$@" -- "$name" - >/dev/null
"#;
        let mut cmd = Cmd::script("podman secret create", create)
            .arg(name)
            .arg(value);
        if let Some(old) = old {
            // The new one would otherwise have neither.
            cmd = cmd.arg("--replace").arg(format!("--driver={}", old.driver));
            for (label, value) in &old.labels {
                cmd = cmd.arg(format!("--label={label}={value}"));
            }
        }
        self.run(cmd).await.map(|_| ())
    }

    pub(crate) async fn secret_value(&self, name: &str) -> Result<String> {
        let show = "exec podman secret inspect --showsecret --format '{{.SecretData}}' -- \"$1\"";
        let cmd = Cmd::script("podman secret inspect", show).arg(name);
        let out = self.run(cmd).await?;
        let text = String::from_utf8(out.stdout).map_err(|_| Error::Unexpected {
            what: "podman".to_string(),
            detail: "the secret isn't text".to_string(),
        })?;
        // One is podman's own.
        Ok(text.strip_suffix('\n').unwrap_or(&text).to_string())
    }

    pub(crate) async fn remove_secret(&self, name: &str) -> Result<()> {
        let cmd = Cmd::program(&["podman", "secret", "rm", "--", name]);
        self.run(cmd).await.map(|_| ())
    }

    /// Asks the registry whether it's right, and keeps it only then. Afterwards
    /// it's no longer the one until the next restart that counts.
    pub(crate) async fn log_in(&self, registry: &str, user: &str, password: &str) -> Result<()> {
        let login = r#"
mkdir -p -- "${saved%/*}" || exit 1
printf %s "$3" | podman login --authfile "$saved" --username="$2" --password-stdin -- "$1" >/dev/null || exit
[ ! -e "$session" ] || podman logout --authfile "$session" -- "$1" >/dev/null 2>&1
exit 0
"#;
        let cmd = script("podman login", login)
            .arg(registry)
            .arg(user)
            .arg(password);
        self.run(cmd.timeout(LOGIN)).await.map(|_| ())
    }

    pub(crate) async fn log_out(&self, login: &Login) -> Result<()> {
        let logout = r#"
registry=$1
shift
for place; do
  case $place in session) f=$session ;; *) f=$saved ;; esac
  podman logout --authfile "$f" -- "$registry" >/dev/null || exit
done
"#;
        let mut cmd = script("podman logout", logout).arg(&login.registry);
        for (place, there) in [("saved", login.saved), ("session", login.session)] {
            if there {
                cmd = cmd.arg(place);
            }
        }
        self.run(cmd).await.map(|_| ())
    }
}

fn unexpected(detail: &str) -> Error {
    Error::Unexpected {
        what: "podman".to_string(),
        detail: detail.to_string(),
    }
}

fn read_secrets(json: &[u8]) -> serde_json::Result<Vec<Secret>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Found {
        updated_at: String,
        spec: Spec,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Spec {
        name: String,
        driver: Driver,
        labels: Option<BTreeMap<String, String>>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Driver {
        name: String,
    }
    if json.trim_ascii().is_empty() {
        return Ok(Vec::new());
    }
    let found: Vec<Found> = serde_json::from_slice(json)?;
    let secrets = found.into_iter().map(|found| Secret {
        name: found.spec.name,
        changed: found.updated_at,
        driver: found.spec.driver.name,
        labels: found.spec.labels.unwrap_or_default(),
    });
    let mut secrets: Vec<_> = secrets.collect();
    secrets.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(secrets)
}

fn read_volumes(json: &[u8]) -> serde_json::Result<Vec<Volume>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Found {
        name: String,
        driver: String,
        #[serde(default)]
        anonymous: bool,
    }
    if json.trim_ascii().is_empty() {
        return Ok(Vec::new());
    }
    // Podman may have none, and says null then.
    let found: Option<Vec<Found>> = serde_json::from_slice(json)?;
    let named = found.into_iter().flatten().filter(|found| !found.anonymous);
    let mut volumes: Vec<_> = named
        .map(|Found { name, driver, .. }| Volume { name, driver })
        .collect();
    volumes.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(volumes)
}

/// Those in an `auth.json`. None if there is no such file, or it isn't one:
/// podman can't log in with it either.
fn registries(json: &[u8]) -> BTreeSet<String> {
    #[derive(Default, Deserialize)]
    struct File {
        #[serde(default)]
        auths: BTreeMap<String, serde::de::IgnoredAny>,
    }
    let file: File = serde_json::from_slice(json).unwrap_or_default();
    file.auths.into_keys().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_podman_says() {
        let json = br#"[{"ID": "1", "CreatedAt": "x", "UpdatedAt": "2026-12-27T09:43:54.04Z",
            "Spec": {"Name": "b", "Driver": {"Name": "file", "Options": {"path": "/x"}}, "Labels": {"k": "v"}}},
            {"UpdatedAt": "y", "Spec": {"Name": "a", "Driver": {"Name": "pass"}, "Labels": null}}]"#;
        let secrets = read_secrets(json).unwrap();
        assert_eq!((&*secrets[0].name, &*secrets[0].driver), ("a", "pass"));
        assert_eq!(secrets[1].labels["k"], "v");
        assert!(read_secrets(b"\n").unwrap().is_empty());
        let json = br#"[{"Name": "b", "Driver": "local", "Options": {}}, {"Name": "7b", "Driver": "local", "Anonymous": true}, {"Name": "a", "Driver": "image"}]"#;
        let volumes = read_volumes(json).unwrap();
        let volumes: Vec<_> = volumes.iter().map(|v| (&*v.name, &*v.driver)).collect();
        assert_eq!(volumes, [("a", "image"), ("b", "local")]);
        assert!(read_volumes(b"").unwrap().is_empty() && read_volumes(b"null").unwrap().is_empty());
        let json = br#"{"auths": {"ghcr.io": {"auth": ""}, "a.io/x": {}}, "credHelpers": {}}"#;
        assert_eq!(registries(json).len(), 2);
        assert!(registries(b"").is_empty() && registries(b"no").is_empty());
    }

    #[test]
    fn variables_that_count() {
        let names = |all: &[&str]| all.iter().map(|n| n.to_string()).collect();
        let value = |name: &str| (name.to_string(), format!("{name}'s"));
        let reading = Reading {
            files: vec![
                ("50-sooth.conf".to_string(), names(&["A", "B"])),
                ("60-mine.conf".to_string(), names(&["B", "NEW"])),
            ],
            environment: ["A", "B", "HOME", "PATH"].map(value).into(),
            ..Reading::default()
        };
        let text = "[Container]\nImage=x\nVolume=${HOME}/${GONE}:/a\n";
        let unit = Unit {
            name: quadlet::FileName::parse("a.container").unwrap(),
            folder: quadlet::FolderPath::parse("").unwrap(),
            file: quadlet::QuadletFile::parse(text),
        };
        let found = reading.supplies(std::iter::once(&unit)).variables;
        let found: Vec<_> = found
            .iter()
            .map(|v| (&*v.name, v.value.as_deref(), v.file.as_deref(), v.is_ours()))
            .collect();
        let expected = [
            ("A", Some("A's"), Some("50-sooth.conf"), true),
            ("B", Some("B's"), Some("60-mine.conf"), false),
            ("HOME", Some("HOME's"), None, false),
            ("NEW", None, Some("60-mine.conf"), false),
        ];
        assert_eq!(found, expected);
    }
}
