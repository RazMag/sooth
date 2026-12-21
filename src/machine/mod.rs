//! One machine sooth manages, wherever it is. Everything the UI needs from a
//! host -- its facts, its quadlets with their live status, start/stop/restart,
//! editing, moving and deleting a quadlet, and the journal -- goes through
//! [`Machine`], so a page renders the same
//! whether the units live on this host ([`local::LocalMachine`]) or on an
//! agent reached over its API ([`remote::RemoteMachine`], speaking to
//! [`api::router`] on the far side).
//!
//! An enum rather than a trait object: there are exactly two real kinds of
//! machine (plus a test double), and an enum keeps the calls plain `async fn`s
//! with no boxing.
//!
//! What crosses the wire is a [`UnitRecord`]: a quadlet's file name, group and
//! raw text, plus its status. The receiving side parses the text again with
//! the same parser the local path uses, so a remote unit is a normal
//! [`QuadletUnit`] by the time a template sees it.

pub mod api;
#[cfg(test)]
pub mod fake;
pub mod local;
pub mod remote;

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::health::Health;
use crate::journal::LogLine;
use crate::quadlet::{QuadletError, QuadletUnit, UnitKind, naming, parser};
use crate::systemd::UnitStatus;

/// What a machine says about itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facts {
    pub hostname: String,
    pub arch: String,
    /// `/etc/os-release`'s `PRETTY_NAME`, when readable.
    pub os: Option<String>,
    pub sooth_version: String,
    pub quadlet_dir: String,
    pub health: Health,
    /// The agent API version it speaks (`link::API_VERSION`); 0 from an
    /// agent too old to say.
    #[serde(default)]
    pub api_version: u32,
    /// Its self-update setting, which only an agent reports (`GET /info`);
    /// `None` from this hub's own machine and from older agents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update: Option<crate::selfupdate::UpdatePolicy>,
}

/// A quadlet as it travels between machines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitRecord {
    pub file_name: String,
    pub group: String,
    pub raw: String,
    /// Live status, when it was asked for (see [`Machine::units`]).
    pub status: Option<UnitStatus>,
}

impl UnitRecord {
    pub fn new(unit: &QuadletUnit, status: Option<UnitStatus>) -> Self {
        Self {
            file_name: unit.file_name.clone(),
            group: unit.group.clone(),
            raw: unit.raw.clone(),
            status,
        }
    }

    /// Parses the record back into a unit, as if it sat under `root`. The
    /// file name is checked the same way discovery checks one on disk, so a
    /// record can't smuggle in a path or an unknown kind.
    pub fn into_unit(self, root: &Path) -> Result<(QuadletUnit, Option<UnitStatus>), AppError> {
        let invalid = |msg: String| AppError::from(QuadletError::Validation(msg));
        if self.file_name.contains('/') || self.file_name.starts_with('.') {
            return Err(invalid(format!("bad unit file name '{}'", self.file_name)));
        }
        if !self.group.is_empty() && !naming::valid_group(&self.group) {
            return Err(invalid(format!("bad group '{}'", self.group)));
        }
        let kind = naming::kind_of(&self.file_name).ok_or_else(|| {
            invalid(format!(
                "unrecognized quadlet extension: {}",
                self.file_name
            ))
        })?;
        let sections = parser::parse(&self.raw)?;
        let path = root.join(naming::compose_rel_path(&self.group, &self.file_name));
        let unit = QuadletUnit {
            file_name: self.file_name,
            group: self.group,
            path,
            kind,
            sections,
            raw: self.raw,
            port_notes: Default::default(),
        };
        Ok((unit, self.status))
    }
}

/// A systemd action a machine runs on one unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Start,
    Stop,
    Restart,
}

impl Action {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "start" => Some(Self::Start),
            "stop" => Some(Self::Stop),
            "restart" => Some(Self::Restart),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
        }
    }
}

/// Units with their status, plus every unit on the machine -- the shape
/// [`Machine::units`] answers in.
pub type UnitListing = (Vec<(QuadletUnit, UnitStatus)>, Vec<QuadletUnit>);

#[derive(Clone)]
pub enum Machine {
    Local(local::LocalMachine),
    Remote(remote::RemoteMachine),
    #[cfg(test)]
    Fake(fake::FakeMachine),
}

impl Machine {
    pub async fn facts(&self) -> Result<Facts, AppError> {
        match self {
            Self::Local(m) => Ok(m.facts()),
            Self::Remote(m) => m.facts().await,
            #[cfg(test)]
            Self::Fake(m) => Ok(m.facts()),
        }
    }

    /// Every quadlet on the machine as records; those of `kinds` carry their
    /// live status (templates never do, they have no service of their own).
    pub async fn records(&self, kinds: &[UnitKind]) -> Result<Vec<UnitRecord>, AppError> {
        match self {
            Self::Local(m) => m.records(kinds).await,
            Self::Remote(m) => m.records(kinds).await,
            #[cfg(test)]
            Self::Fake(m) => Ok(m.records(kinds)),
        }
    }

    /// The units of `kinds` with their status, and every unit on the machine
    /// (for columns that resolve references across kinds).
    pub async fn units(&self, kinds: &[UnitKind]) -> Result<UnitListing, AppError> {
        if let Self::Local(m) = self {
            return m.units(kinds).await;
        }
        let root = self.root();
        let mut with_status = Vec::new();
        let mut all = Vec::new();
        for record in self.records(kinds).await? {
            let (unit, status) = record.into_unit(&root)?;
            if kinds.contains(&unit.kind) {
                with_status.push((unit.clone(), status.unwrap_or_else(UnitStatus::not_found)));
            }
            all.push(unit);
        }
        Ok((with_status, all))
    }

    pub async fn status(&self, file_name: &str) -> Result<UnitStatus, AppError> {
        match self {
            Self::Local(m) => m.status(file_name).await,
            Self::Remote(m) => m.status(file_name).await,
            #[cfg(test)]
            Self::Fake(m) => m.status(file_name),
        }
    }

    /// Runs `action` on the unit and returns its status afterwards.
    pub async fn act(&self, file_name: &str, action: Action) -> Result<UnitStatus, AppError> {
        match self {
            Self::Local(m) => m.act(file_name, action).await,
            Self::Remote(m) => m.act(file_name, action).await,
            #[cfg(test)]
            Self::Fake(m) => m.act(file_name, action),
        }
    }

    /// The last `lines` journal entries of the unit.
    pub async fn logs(&self, file_name: &str, lines: u32) -> Result<Vec<LogLine>, AppError> {
        match self {
            Self::Local(m) => m.logs(file_name, lines).await,
            Self::Remote(m) => m.logs(file_name, lines).await,
            #[cfg(test)]
            Self::Fake(m) => m.logs(file_name),
        }
    }

    /// Writes a new quadlet `file_name` under `group`, refused if the name
    /// is taken anywhere there. `env` is a Container's or Build's
    /// environment variables (see `LocalMachine::create_unit`).
    pub async fn create_unit(
        &self,
        file_name: &str,
        group: &str,
        contents: &str,
        env: &[(String, String)],
    ) -> Result<(), AppError> {
        match self {
            Self::Local(m) => m.create_unit(file_name, group, contents, env).await,
            Self::Remote(m) => m.create_unit(file_name, group, contents, env).await,
            #[cfg(test)]
            Self::Fake(m) => m.create_unit(file_name, group, contents, env),
        }
    }

    /// Replaces the text of the existing quadlet `file_name`, in its group.
    /// The text is checked first; a bad file is a `QuadletError::Validation`.
    pub async fn write_unit(&self, file_name: &str, contents: &str) -> Result<(), AppError> {
        match self {
            Self::Local(m) => m.write_unit(file_name, contents).await,
            Self::Remote(m) => m.write_unit(file_name, contents).await,
            #[cfg(test)]
            Self::Fake(m) => m.write_unit(file_name, contents),
        }
    }

    /// Files the quadlet `file_name` under `group` (blank for the root).
    pub async fn move_unit(&self, file_name: &str, group: &str) -> Result<(), AppError> {
        match self {
            Self::Local(m) => m.move_unit(file_name, group).await,
            Self::Remote(m) => m.move_unit(file_name, group).await,
            #[cfg(test)]
            Self::Fake(m) => m.move_unit(file_name, group),
        }
    }

    /// The environment file of the quadlet `file_name` (none for a kind
    /// that takes no environment file).
    pub async fn unit_env(&self, file_name: &str) -> Result<api::UnitEnv, AppError> {
        match self {
            Self::Local(m) => m.unit_env(file_name),
            Self::Remote(m) => m.unit_env(file_name).await,
            #[cfg(test)]
            Self::Fake(m) => m.unit_env(file_name),
        }
    }
    /// The podman secrets there: names and dates, never values.
    pub async fn secrets(&self) -> Result<Vec<crate::secrets::SecretInfo>, AppError> {
        match self {
            Self::Local(_) => Ok(crate::secrets::list().await?),
            Self::Remote(m) => m.secrets().await,
            #[cfg(test)]
            Self::Fake(m) => Ok(m.secrets()),
        }
    }
    /// Creates or (with `replace`) overwrites the secret `name`, then, with
    /// `restart`, restarts the units using it that are running or failed.
    pub async fn set_secret(
        &self,
        name: &str,
        value: &str,
        replace: bool,
        restart: bool,
    ) -> Result<api::SecretRestarts, AppError> {
        match self {
            Self::Local(m) => m.set_secret(name, value, replace, restart).await,
            Self::Remote(m) => m.set_secret(name, value, replace, restart).await,
            #[cfg(test)]
            Self::Fake(m) => m.set_secret(name, value, replace, restart),
        }
    }
    /// The registry logins there: names and users, never passwords.
    pub async fn registries(&self) -> Result<Vec<crate::registries::RegistryLogin>, AppError> {
        match self {
            Self::Local(_) => Ok(crate::registries::list().await?),
            Self::Remote(m) => m.registries().await,
            #[cfg(test)]
            Self::Fake(m) => Ok(m.registries()),
        }
    }
    /// `podman login` there, saved so it outlasts a reboot.
    pub async fn registry_login(
        &self,
        registry: &str,
        username: &str,
        password: &str,
    ) -> Result<crate::registries::LoginOutcome, AppError> {
        match self {
            Self::Local(_) => Ok(crate::registries::login(registry, username, password).await?),
            Self::Remote(m) => m.registry_login(registry, username, password).await,
            #[cfg(test)]
            Self::Fake(m) => m.registry_login(registry, username, password),
        }
    }
    /// Logs out of `registry` there, from every file it's stored in.
    pub async fn registry_logout(&self, registry: &str) -> Result<(), AppError> {
        match self {
            Self::Local(_) => Ok(crate::registries::logout(registry).await?),
            Self::Remote(m) => m.registry_logout(registry).await,
            #[cfg(test)]
            Self::Fake(m) => m.registry_logout(registry),
        }
    }
    /// Saves the session-only login for `registry` there, so it outlasts a
    /// reboot.
    pub async fn registry_make_permanent(&self, registry: &str) -> Result<(), AppError> {
        match self {
            Self::Local(_) => Ok(crate::registries::make_permanent(registry).await?),
            Self::Remote(m) => m.registry_make_permanent(registry).await,
            #[cfg(test)]
            Self::Fake(m) => m.registry_make_permanent(registry),
        }
    }
    /// The `${NAME}`s configured there or referenced by a unit there.
    pub async fn host_vars(&self) -> Result<Vec<crate::hostenv::HostVar>, AppError> {
        match self {
            Self::Local(m) => m.host_vars().await,
            Self::Remote(m) => m.host_vars().await,
            #[cfg(test)]
            Self::Fake(m) => Ok(m.host_vars()),
        }
    }
    /// Sets the host variable there; answers whether the running manager
    /// took it now (otherwise it applies at the next login).
    pub async fn set_host_var(&self, name: &str, value: &str) -> Result<bool, AppError> {
        match self {
            Self::Local(m) => m.set_host_var(name, value).await,
            Self::Remote(m) => m.set_host_var(name, value).await,
            #[cfg(test)]
            Self::Fake(m) => m.set_host_var(name, value),
        }
    }
    /// Removes a host variable sooth set there.
    pub async fn unset_host_var(&self, name: &str) -> Result<bool, AppError> {
        match self {
            Self::Local(m) => m.unset_host_var(name).await,
            Self::Remote(m) => m.unset_host_var(name).await,
            #[cfg(test)]
            Self::Fake(m) => m.unset_host_var(name),
        }
    }
    /// Deletes the quadlet `file_name`.
    pub async fn delete_unit(&self, file_name: &str) -> Result<(), AppError> {
        match self {
            Self::Local(m) => m.delete_unit(file_name).await,
            Self::Remote(m) => m.delete_unit(file_name).await,
            #[cfg(test)]
            Self::Fake(m) => m.delete_unit(file_name),
        }
    }

    /// Where the machine's quadlets live, for the paths of parsed records.
    fn root(&self) -> std::path::PathBuf {
        match self {
            Self::Local(m) => m.quadlet_dir().to_path_buf(),
            Self::Remote(_) => std::path::PathBuf::from("/"),
            #[cfg(test)]
            Self::Fake(_) => std::path::PathBuf::from("/fake"),
        }
    }
}

/// The largest journal tail one request may ask for.
pub const MAX_LOG_LINES: u32 = 5000;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_parses_back_into_the_same_unit() {
        let record = UnitRecord {
            file_name: "web.container".into(),
            group: "media".into(),
            raw: "[Container]\nImage=nginx\n".into(),
            status: Some(UnitStatus::not_found()),
        };
        let (unit, status) = record.clone().into_unit(Path::new("/q")).unwrap();
        assert_eq!(unit.kind, UnitKind::Container);
        assert_eq!(unit.rel_path(), "media/web.container");
        assert_eq!(unit.path, Path::new("/q/media/web.container"));
        assert_eq!(
            unit.section("Container").unwrap().get("Image"),
            Some("nginx")
        );
        assert_eq!(UnitRecord::new(&unit, status), record);
    }

    #[test]
    fn a_record_with_a_bad_name_is_refused() {
        let bad = |file_name: &str, group: &str| UnitRecord {
            file_name: file_name.into(),
            group: group.into(),
            raw: "[Container]\n".into(),
            status: None,
        };
        let root = Path::new("/q");
        assert!(bad("web.service", "").into_unit(root).is_err());
        assert!(bad("../web.container", "").into_unit(root).is_err());
        assert!(bad("web.container", "../etc").into_unit(root).is_err());
        assert!(bad("web.container", "ok/group").into_unit(root).is_ok());
    }

    #[test]
    fn actions_round_trip_their_names() {
        for a in [Action::Start, Action::Stop, Action::Restart] {
            assert_eq!(Action::parse(a.as_str()), Some(a));
        }
        assert_eq!(Action::parse("enable"), None);
    }
}
