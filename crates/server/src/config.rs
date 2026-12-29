//! `config.toml` and the `SOOTH_` variables. Keys v1 had and v2 doesn't are
//! ignored, so v2 starts with v1's file and keeps its login.

use std::borrow::Borrow;
use std::collections::BTreeSet;
use std::fmt;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};

use anyhow::{Context, bail, ensure};
use figment::Figment;
use figment::providers::{Env, Format, Toml};
use host::files::Files;
use host::{SshHost, Transport};
use serde::{Deserialize, Serialize};
use sync::mirror::Author;

/// What a machine is called, in addresses and on screen.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct MachineId(String);

impl MachineId {
    /// The machine sooth runs on.
    pub fn local() -> Self {
        Self("local".to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// So that a map of machines can be asked for a name from a request.
impl Borrow<str> for MachineId {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for MachineId {
    type Error = String;

    fn try_from(name: String) -> Result<Self, String> {
        let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        if name.is_empty() || name.len() > 40 || name.starts_with('-') || !name.chars().all(plain) {
            return Err(format!(
                "{name:?} can't be a machine's name: use lowercase letters, digits and '-'"
            ));
        }
        Ok(Self(name))
    }
}

impl From<MachineId> for String {
    fn from(id: MachineId) -> Self {
        id.0
    }
}

impl fmt::Display for MachineId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A machine besides this one: a `[[machines]]` table.
#[derive(Debug, Clone, Deserialize)]
pub struct MachineConfig {
    pub name: MachineId,
    /// Where to connect, in the form `ssh` takes. Anything more, such as a
    /// port or a key, belongs in `~/.ssh/config`.
    pub ssh: String,
    /// The folder on it for backups of volumes, if it isn't the usual one.
    pub backups: Option<String>,
}

/// `[image_tags]`, of which v1 has more.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ImageTags {
    /// For how long sooth goes by what a registry has said.
    pub poll_interval_secs: u64,
}

impl Default for ImageTags {
    fn default() -> Self {
        Self {
            poll_interval_secs: 6 * 60 * 60,
        }
    }
}

/// `[git]`: who commits are made as, if not as git does for the user.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Git {
    pub name: Option<String>,
    pub email: Option<String>,
}

impl Git {
    pub(crate) fn author(&self) -> Option<Author> {
        let author = Author {
            name: self.name.clone()?,
            email: self.email.clone()?,
        };
        author.is_valid().then_some(author)
    }
}

#[derive(Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    pub bind_addr: SocketAddr,
    /// This machine's quadlet folder, if it isn't the usual one.
    pub quadlet_dir: Option<PathBuf>,
    /// This machine's folder for backups of volumes, if it isn't the usual one.
    pub backup_dir: Option<String>,
    /// An argon2 hash, from `--hash-password`.
    pub auth_password_hash: String,
    /// Whether browsers send the session cookie over HTTPS only. For use
    /// behind a proxy that does TLS.
    pub cookie_secure: bool,
    pub log_filter: Option<String>,
    pub session_idle_timeout_secs: u64,
    pub machines: Vec<MachineConfig>,
    pub image_tags: ImageTags,
    pub git: Git,
    /// Where it was read from. Machines are added there.
    #[serde(skip)]
    pub path: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bind_addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 8420)),
            quadlet_dir: None,
            backup_dir: None,
            auth_password_hash: String::new(),
            cookie_secure: false,
            log_filter: None,
            session_idle_timeout_secs: 12 * 60 * 60,
            machines: Vec::new(),
            image_tags: ImageTags::default(),
            git: Git::default(),
            path: PathBuf::new(),
        }
    }
}

impl Config {
    /// The variables win over the file, which doesn't have to exist.
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let config = Self::read(Figment::from(Toml::file(path)).merge(variables()))
            .with_context(|| format!("can't use the config ({})", path.display()))?;
        Ok(Self {
            path: path.to_path_buf(),
            ..config
        })
    }

    /// The machines sooth would have if this were in the file.
    pub(crate) fn machines_in(text: &str) -> anyhow::Result<Vec<MachineConfig>> {
        Ok(Self::of(text)?.machines)
    }

    /// What it would be if this were in the file.
    pub(crate) fn of(text: &str) -> anyhow::Result<Self> {
        Self::read(Figment::from(Toml::string(text)).merge(variables()))
    }

    /// Where the backups of a machine would be if this were in the file.
    pub(crate) fn backups_in(text: &str, id: &MachineId) -> anyhow::Result<Option<String>> {
        let config = Self::of(text)?;
        if *id == MachineId::local() {
            return Ok(config.backup_dir);
        }
        let machine = config.machines.into_iter().find(|m| m.name == *id);
        Ok(machine.and_then(|m| m.backups))
    }

    fn read(figment: Figment) -> anyhow::Result<Self> {
        let config: Self = figment.extract().map_err(Box::new)?;
        ensure!(
            !config.auth_password_hash.trim().is_empty(),
            "there is no password yet: set auth_password_hash to what --hash-password prints"
        );
        if let Err(e) = argon2::PasswordHash::new(&config.auth_password_hash) {
            bail!("auth_password_hash isn't an argon2 hash: {e}");
        }
        let Git { name, email } = &config.git;
        ensure!(
            config.git.author().is_some() || (name.is_none() && email.is_none()),
            "[git] needs both a name and an email"
        );
        config.machines()?;
        Ok(config)
    }

    /// This machine first, then the others.
    pub(crate) fn machines(&self) -> anyhow::Result<Vec<Found>> {
        let folder = match &self.quadlet_dir {
            Some(dir) => dir.to_str().context("quadlet_dir isn't text")?,
            None => "",
        };
        let local = Files::at(Transport::Local, folder);
        let checked = |name: &MachineId, folder: &Option<String>| {
            if let Some(folder) = folder {
                ensure!(
                    is_folder(folder),
                    "{name}: {folder:?} isn't the full path of a folder"
                );
            }
            anyhow::Ok(folder.clone().unwrap_or_default())
        };
        let id = MachineId::local();
        let mut all = vec![Found {
            backups: checked(&id, &self.backup_dir)?,
            id,
            ssh: None,
            files: local,
        }];
        let mut names = BTreeSet::from([MachineId::local()]);
        for MachineConfig { name, ssh, backups } in &self.machines {
            ensure!(names.insert(name.clone()), "two machines are called {name}");
            let host = SshHost::parse(ssh)
                .with_context(|| format!("{name}: {ssh:?} isn't a host ssh can connect to"))?;
            let files = Files::new(Transport::ssh(host.clone())?);
            all.push(Found {
                id: name.clone(),
                ssh: Some(host),
                files,
                backups: checked(name, backups)?,
            });
        }
        Ok(all)
    }
}

/// A machine, and how to connect to it.
pub(crate) struct Found {
    pub id: MachineId,
    /// `None` for the one sooth runs on.
    pub ssh: Option<SshHost>,
    pub files: Files,
    /// Empty for the usual folder.
    pub backups: String,
}

/// Whether it can be the folder for backups: a full path on one line.
pub(crate) fn is_folder(path: &str) -> bool {
    path.starts_with('/') && !path.contains(char::is_control)
}

fn variables() -> Env {
    Env::prefixed("SOOTH_")
}

pub(crate) fn default_path() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_default();
    base.join("sooth").join("config.toml")
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str =
        "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHQ$RdescudvJCsgt3ub+b7dWRWJTmaaJObG";

    fn read(text: &str) -> Result<Config, String> {
        let toml = format!("auth_password_hash = \"{HASH}\"\n{text}");
        Config::read(Figment::from(Toml::string(&toml))).map_err(|e| format!("{e:#}"))
    }

    #[test]
    fn a_config_from_v1() {
        let config = read(
            r#"
            bind_addr = "0.0.0.0:9000"
            quadlet_dir = "/srv/quadlets"
            cookie_secure = true
            github_token = "x"
            [[git_syncs]]
            group = "media"
            remote = "https://example.org/x.git"
            [self_update]
            mode = "auto"
            "#,
        )
        .unwrap();
        assert_eq!(config.bind_addr.port(), 9000);
        assert_eq!(config.auth_password_hash, HASH);
        assert!(config.cookie_secure);
        assert_eq!(config.session_idle_timeout_secs, 43_200);
        assert_eq!(config.machines().unwrap().len(), 1);
        assert_eq!(config.image_tags.poll_interval_secs, 21_600);
        let daily = read("[image_tags]\nenabled = false\npoll_interval_secs = 86400\n");
        assert_eq!(daily.unwrap().image_tags.poll_interval_secs, 86_400);
    }

    #[test]
    fn who_commits() {
        assert!(read("").unwrap().git.author().is_none());
        let me = read("[git]\nname = \"Me\"\nemail = \"me@home\"\n").unwrap();
        assert_eq!(me.git.author().unwrap().name, "Me");
        for half in ["name = \"Me\"", "name = \"M<e\"\nemail = \"a@b\""] {
            assert!(read(&format!("[git]\n{half}\n")).is_err(), "{half}");
        }
    }

    #[test]
    fn a_password_is_required() {
        let without = Config::read(Figment::from(Toml::string("")));
        assert!(
            without
                .err()
                .unwrap()
                .to_string()
                .contains("--hash-password")
        );
        let plain = Config::read(Figment::from(Toml::string("auth_password_hash = \"x\"")));
        assert!(plain.err().unwrap().to_string().contains("argon2"));
    }

    #[test]
    fn machines_need_names_of_their_own() {
        let machine =
            |name: &str, ssh: &str| format!("[[machines]]\nname = \"{name}\"\nssh = \"{ssh}\"\n");
        for (text, said) in [
            (machine("local", "nas"), "two machines are called local"),
            (machine("a", "x") + &machine("a", "y"), "two machines"),
            (machine("My NAS", "nas"), "lowercase"),
            (machine("nas", "-oProxyCommand=x"), "nas"),
        ] {
            let error = read(&text).err().unwrap();
            assert!(error.contains(said), "{error}");
        }
    }
}
