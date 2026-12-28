//! What sooth has to know of folders that come from git. Setting one up is in
//! `crates/sync`, and so is the program that brings it up to date.

use std::time::Duration;

use quadlet::{FolderPath, ServiceName, Unit, UnitKind};

use crate::command::Cmd;
use crate::machine::ChangeError;
use crate::model::{LiveUnit, Snapshot};
use crate::supplies::Supplies;
use crate::{Error, Machine, Result};

/// What a sync's `Environment=` says of a variable. The last one counts, also if
/// it's empty.
pub fn variable(unit: &Unit, name: &str) -> Option<String> {
    let all = unit.get_all("Environment");
    all.into_iter().rev().find_map(|line| value_in(line, name))
}

/// The value, if the line sets that variable and no other.
pub fn value_in(line: &str, name: &str) -> Option<String> {
    let quoted = line.strip_prefix('"').and_then(|l| l.strip_suffix('"'));
    let one = quoted.or_else(|| (!line.contains([' ', '"', '\''])).then_some(line))?;
    let value = one.strip_prefix(name)?.strip_prefix('=')?;
    // Anything else after a `%` stands for something on the machine.
    Some(value.replace("%%", "%"))
}

/// The folder this quadlet brings up to date from git, if it's a sync.
pub fn folder_of(unit: &Unit) -> Option<FolderPath> {
    if unit.kind() != UnitKind::Container {
        return None;
    }
    variable(unit, "SYNC_REMOTE")?;
    let folder = FolderPath::parse(&variable(unit, "SYNC_FOLDER")?).ok()?;
    (!folder.is_root()).then_some(folder)
}

impl Snapshot {
    /// The syncs, each with its folder.
    pub fn syncs(&self) -> impl Iterator<Item = (&LiveUnit, FolderPath)> {
        let all = self.units.values();
        all.filter_map(|live| Some((&**live, folder_of(&live.whole)?)))
    }

    /// The folder from git that this path is in, or is.
    pub fn synced(&self, path: &str) -> Option<FolderPath> {
        let mut folders = self.syncs().map(|(_, folder)| folder);
        folders.find(|folder| is_or_is_in(path, folder.as_str()))
    }
}

pub fn is_or_is_in(path: &str, folder: &str) -> bool {
    let rest = path.strip_prefix(folder);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

const KEY: Duration = Duration::from_secs(30);

impl Machine {
    /// An edit in a folder from git would keep its sync from going on.
    pub(crate) fn not_synced(&self, path: &str) -> Result<(), ChangeError> {
        match self.snapshot().synced(path) {
            Some(folder) => Err(ChangeError::Synced(folder)),
            None => Ok(()),
        }
    }

    /// The same, if a folder from git is anywhere below it.
    pub(crate) fn none_synced_in(&self, folder: &FolderPath) -> Result<(), ChangeError> {
        self.not_synced(folder.as_str())?;
        let snapshot = self.snapshot();
        let mut below = snapshot.syncs().map(|(_, one)| one);
        match below.find(|one| is_or_is_in(one.as_str(), folder.as_str())) {
            Some(one) => Err(ChangeError::Synced(one)),
            None => Ok(()),
        }
    }

    /// Makes a key for `ssh`, and gives the half that everyone may know. The other
    /// one becomes a podman secret, and never leaves the machine.
    pub async fn make_key(&self, secret: &str) -> Result<String> {
        let make = r#"
command -v ssh-keygen >/dev/null || exit 9
d=$(mktemp -d -- "${XDG_RUNTIME_DIR:-/tmp}/sooth-XXXXXX") || exit 1
trap 'rm -rf -- "$d"' EXIT
ssh-keygen -q -t ed25519 -N '' -C "$1" -f "$d/key" </dev/null >/dev/null &&
  podman secret create -- "$1" "$d/key" >/dev/null &&
  cat -- "$d/key.pub"
"#;
        let key = self.key("making a key", make, secret).await?;
        let is_it = |s: &Supplies| s.secrets.iter().any(|s| s.name == secret);
        self.shown(is_it).await;
        Ok(key)
    }

    /// The half of a key that everyone may know, from the secret with the other one.
    pub async fn public_key(&self, secret: &str) -> Result<String> {
        let show = r#"
command -v ssh-keygen >/dev/null || exit 9
key=$(podman secret inspect --showsecret --format '{{.SecretData}}' -- "$1") || exit 1
printf '%s\n' "$key" | ssh-keygen -y -P '' -f /dev/stdin
"#;
        self.key("reading the key", show, secret).await
    }

    async fn key(&self, what: &str, script: &str, secret: &str) -> Result<String> {
        let cmd = Cmd::script(what, script).arg(secret).timeout(KEY);
        match self.transport()?.run(cmd).await {
            Ok(out) => Ok(out.text().trim().to_string()),
            Err(Error::Failed { code: 9, .. }) => Err(Error::Missing("ssh-keygen".to_string())),
            Err(e) => Err(e),
        }
    }

    /// Stops these services, first those that run something, and then what they
    /// ran with. The error is about the first that didn't stop.
    pub async fn stop_all(&self, units: &[&LiveUnit]) -> Result<(), ChangeError> {
        let systemd = self.systemd().map_err(crate::files::WriteError::from)?;
        let runs = |unit: &LiveUnit| {
            let kind = unit.unit.kind();
            matches!(kind, UnitKind::Container | UnitKind::Pod | UnitKind::Kube)
        };
        for first in [true, false] {
            let now = units.iter().filter(|unit| runs(unit) == first);
            let now = now.filter(|unit| unit.state.is_some());
            let services: Vec<&ServiceName> = now.map(|unit| &unit.service).collect();
            let stops = services
                .into_iter()
                .map(|service| crate::machine::stop(&systemd, service));
            for stopped in futures_util::future::join_all(stops).await {
                stopped?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use quadlet::{FileName, QuadletFile};

    use super::*;

    fn unit(text: &str) -> Unit {
        Unit {
            name: FileName::parse("a-sync.container").unwrap(),
            folder: FolderPath::default(),
            file: QuadletFile::parse(text),
        }
    }

    #[test]
    fn which_folder() {
        let sync = "[Container]\nEnvironment=SYNC_REMOTE=https://x.example/a%%20b\n\
                    Environment=\"SYNC_FOLDER=apps/media\"\nEnvironment=\"SYNC_PATH=my files\"\n";
        let sync = unit(sync);
        assert_eq!(folder_of(&sync).unwrap().as_str(), "apps/media");
        assert_eq!(
            variable(&sync, "SYNC_REMOTE").unwrap(),
            "https://x.example/a%20b"
        );
        assert_eq!(variable(&sync, "SYNC_PATH").unwrap(), "my files");
        for other in [
            "",
            "Environment=SYNC_FOLDER=media\n",
            "Environment=SYNC_REMOTE=x\nEnvironment=SYNC_FOLDER=\n",
            "Environment=SYNC_REMOTE=x\nEnvironment=SYNC_FOLDER=../x\n",
        ] {
            assert_eq!(folder_of(&unit(&format!("[Container]\n{other}"))), None);
        }
        assert!(is_or_is_in("media/a", "media") && !is_or_is_in("media2", "media"));
    }
}
