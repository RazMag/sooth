//! An in-memory machine for tests: a set of quadlets whose status flips when
//! they're started or stopped, which can be edited, moved and deleted, and a
//! log of the actions it was asked for.

use std::sync::{Arc, Mutex};

use super::{Action, Facts, UnitRecord};
use crate::error::AppError;
use crate::health::Health;
use crate::journal::LogLine;
use crate::quadlet::{QuadletError, UnitKind, naming, writer};
use crate::systemd::UnitStatus;

#[derive(Clone, Default)]
pub struct FakeMachine {
    inner: Arc<Mutex<Inner>>,
}

#[derive(Default)]
struct Inner {
    /// `(group, file_name, raw, active)`.
    units: Vec<(String, String, String, bool)>,
    actions: Vec<(String, Action)>,
    /// Environment variables by file name.
    env: std::collections::HashMap<String, Vec<(String, String)>>,
    /// Podman secrets: name to value.
    secrets: std::collections::BTreeMap<String, String>,
    /// Registry logins: registry to (username, password, saved, session).
    registries: std::collections::BTreeMap<String, (String, String, bool, bool)>,
    /// Host variables sooth set: name to value.
    host_vars: std::collections::BTreeMap<String, String>,
}

impl FakeMachine {
    pub fn with_units(units: &[(&str, &str, &str)]) -> Self {
        let fake = Self::default();
        fake.inner.lock().unwrap().units = units
            .iter()
            .map(|(g, f, raw)| (g.to_string(), f.to_string(), raw.to_string(), false))
            .collect();
        fake
    }

    /// Every action run so far, in order.
    pub fn actions(&self) -> Vec<(String, Action)> {
        self.inner.lock().unwrap().actions.clone()
    }

    pub fn facts(&self) -> Facts {
        Facts {
            hostname: "fake01".into(),
            arch: "x86_64".into(),
            os: Some("Fake Linux".into()),
            sooth_version: env!("CARGO_PKG_VERSION").into(),
            quadlet_dir: "/fake".into(),
            health: Health::default(),
            api_version: crate::link::API_VERSION,
            update: None,
        }
    }

    fn status_of(active: bool) -> UnitStatus {
        if active {
            UnitStatus {
                load_state: "loaded".into(),
                active_state: "active".into(),
                sub_state: "running".into(),
                ..UnitStatus::not_found()
            }
        } else {
            UnitStatus {
                load_state: "loaded".into(),
                ..UnitStatus::not_found()
            }
        }
    }

    pub fn records(&self, kinds: &[UnitKind]) -> Vec<UnitRecord> {
        self.inner
            .lock()
            .unwrap()
            .units
            .iter()
            .map(|(group, file_name, raw, active)| {
                let wanted = naming::kind_of(file_name).is_some_and(|k| kinds.contains(&k));
                UnitRecord {
                    file_name: file_name.clone(),
                    group: group.clone(),
                    raw: raw.clone(),
                    status: wanted.then(|| Self::status_of(*active)),
                }
            })
            .collect()
    }

    pub fn status(&self, file_name: &str) -> Result<UnitStatus, AppError> {
        let inner = self.inner.lock().unwrap();
        let (.., active) = inner
            .units
            .iter()
            .find(|u| u.1 == file_name)
            .ok_or_else(|| AppError::NotFound(file_name.to_string()))?;
        Ok(Self::status_of(*active))
    }

    pub fn act(&self, file_name: &str, action: Action) -> Result<UnitStatus, AppError> {
        let mut inner = self.inner.lock().unwrap();
        let unit = inner
            .units
            .iter_mut()
            .find(|u| u.1 == file_name)
            .ok_or_else(|| AppError::NotFound(file_name.to_string()))?;
        unit.3 = action != Action::Stop;
        let status = Self::status_of(unit.3);
        inner.actions.push((file_name.to_string(), action));
        Ok(status)
    }

    pub fn logs(&self, file_name: &str) -> Result<Vec<LogLine>, AppError> {
        self.status(file_name)?;
        Ok(vec![LogLine {
            realtime_us: 1,
            invocation: Some("run1".into()),
            ident: naming::stem(file_name).to_string(),
            pid: Some("42".into()),
            message: format!("hello from {file_name}"),
        }])
    }

    /// The `(group, raw)` of the unit `file_name`, if it's here.
    pub fn unit(&self, file_name: &str) -> Option<(String, String)> {
        let inner = self.inner.lock().unwrap();
        let u = inner.units.iter().find(|u| u.1 == file_name)?;
        Some((u.0.clone(), u.2.clone()))
    }

    fn with_unit<T>(
        &self,
        file_name: &str,
        change: impl FnOnce(&mut Vec<(String, String, String, bool)>, usize) -> T,
    ) -> Result<T, AppError> {
        let mut inner = self.inner.lock().unwrap();
        let at = inner
            .units
            .iter()
            .position(|u| u.1 == file_name)
            .ok_or_else(|| QuadletError::NotFound(file_name.to_string()))?;
        Ok(change(&mut inner.units, at))
    }

    pub fn create_unit(
        &self,
        file_name: &str,
        group: &str,
        contents: &str,
        env: &[(String, String)],
    ) -> Result<(), AppError> {
        writer::validate_structure(file_name, contents)?;
        let mut inner = self.inner.lock().unwrap();
        if inner.units.iter().any(|u| u.1 == file_name) {
            return Err(QuadletError::Validation(format!("{file_name} already exists")).into());
        }
        if !env.is_empty() {
            inner.env.insert(file_name.to_string(), env.to_vec());
        }
        inner.units.push((
            group.to_string(),
            file_name.to_string(),
            contents.to_string(),
            false,
        ));
        Ok(())
    }

    /// Gives the unit `file_name` these environment variables.
    pub fn set_env(&self, file_name: &str, vars: &[(&str, &str)]) {
        let vars = vars
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        self.inner
            .lock()
            .unwrap()
            .env
            .insert(file_name.to_string(), vars);
    }

    pub fn unit_env(&self, file_name: &str) -> Result<super::api::UnitEnv, AppError> {
        self.with_unit(file_name, |_, _| ())?;
        let vars = self
            .inner
            .lock()
            .unwrap()
            .env
            .get(file_name)
            .cloned()
            .unwrap_or_default();
        Ok(super::api::UnitEnv {
            reference: Some(format!("%h/fake/env/{}.env", naming::stem(file_name))),
            vars,
        })
    }

    pub fn secrets(&self) -> Vec<crate::secrets::SecretInfo> {
        self.inner
            .lock()
            .unwrap()
            .secrets
            .keys()
            .map(|name| crate::secrets::SecretInfo {
                name: name.clone(),
                driver: "file".into(),
                created: "now".into(),
                updated: "now".into(),
            })
            .collect()
    }

    /// The value of the secret `name`, if set.
    pub fn secret(&self, name: &str) -> Option<String> {
        self.inner.lock().unwrap().secrets.get(name).cloned()
    }

    /// Stores the secret like podman would; a restart restarts every unit
    /// naming it in a `Secret=` line.
    pub fn set_secret(
        &self,
        name: &str,
        value: &str,
        replace: bool,
        restart: bool,
    ) -> Result<super::api::SecretRestarts, AppError> {
        let mut inner = self.inner.lock().unwrap();
        if !replace && inner.secrets.contains_key(name) {
            return Err(crate::secrets::SecretsError::Validation(format!(
                "A secret named '{name}' already exists."
            ))
            .into());
        }
        inner.secrets.insert(name.to_string(), value.to_string());
        let mut report = super::api::SecretRestarts::default();
        if restart {
            let users: Vec<String> = inner
                .units
                .iter()
                .filter(|u| {
                    u.2.lines().any(|l| {
                        l.trim()
                            .strip_prefix("Secret=")
                            .is_some_and(|v| v.split(',').next() == Some(name))
                    })
                })
                .map(|u| u.1.clone())
                .collect();
            for user in users {
                inner.actions.push((user.clone(), Action::Restart));
                report.restarted.push(user);
            }
        }
        Ok(report)
    }

    /// The host variables set, all applied live, plus any `${NAME}` a unit
    /// references.
    pub fn host_vars(&self) -> Vec<crate::hostenv::HostVar> {
        let inner = self.inner.lock().unwrap();
        let configured = inner
            .host_vars
            .iter()
            .map(|(name, value)| crate::hostenv::EnvVar {
                name: name.clone(),
                value: value.clone(),
                managed: true,
                source: "50-sooth.conf".into(),
            })
            .collect();
        let live: Vec<(String, String)> = inner
            .host_vars
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let mut used: std::collections::BTreeMap<String, Vec<String>> = Default::default();
        for (_, file, raw, _) in &inner.units {
            for line in raw.lines() {
                let mut rest = line;
                while let Some(at) = rest.find("${") {
                    let tail = &rest[at + 2..];
                    let Some(end) = tail.find('}') else { break };
                    let users = used.entry(tail[..end].to_string()).or_default();
                    if !users.contains(file) {
                        users.push(file.clone());
                    }
                    rest = &tail[end..];
                }
            }
        }
        crate::hostenv::merge(configured, &live, &used)
    }

    pub fn set_host_var(&self, name: &str, value: &str) -> Result<bool, AppError> {
        if let Some(why) = crate::hostenv::check(name, value) {
            return Err(QuadletError::Validation(why.to_string()).into());
        }
        let mut inner = self.inner.lock().unwrap();
        inner.host_vars.insert(name.to_string(), value.to_string());
        Ok(true)
    }

    pub fn unset_host_var(&self, name: &str) -> Result<bool, AppError> {
        match self.inner.lock().unwrap().host_vars.remove(name) {
            Some(_) => Ok(true),
            None => Err(QuadletError::Validation(format!(
                "${{{name}}} isn't one sooth set, so it can't be removed here."
            ))
            .into()),
        }
    }

    pub fn registries(&self) -> Vec<crate::registries::RegistryLogin> {
        self.inner
            .lock()
            .unwrap()
            .registries
            .iter()
            .map(
                |(registry, (user, _, saved, session))| crate::registries::RegistryLogin {
                    registry: registry.clone(),
                    username: Some(user.clone()),
                    saved: *saved,
                    session: *session,
                },
            )
            .collect()
    }

    /// A session-only login, as `podman login` without `--authfile` makes.
    pub fn session_login(&self, registry: &str, username: &str) {
        let mut inner = self.inner.lock().unwrap();
        let entry = inner
            .registries
            .entry(registry.to_string())
            .or_insert_with(|| (String::new(), String::new(), false, false));
        entry.0 = username.to_string();
        entry.3 = true;
    }

    /// The password stored for `registry`, if logged in.
    pub fn registry_password(&self, registry: &str) -> Option<String> {
        let inner = self.inner.lock().unwrap();
        inner.registries.get(registry).map(|e| e.1.clone())
    }

    /// Like podman: the password `wrong` is turned down by the registry.
    /// A saved login clears a session one for the same registry.
    pub fn registry_login(
        &self,
        registry: &str,
        username: &str,
        password: &str,
    ) -> Result<crate::registries::LoginOutcome, AppError> {
        use crate::registries::RegistryError;
        if !crate::registries::valid_registry(registry) {
            return Err(RegistryError::Validation("Not a registry name.".into()).into());
        }
        if password == "wrong" {
            return Err(RegistryError::Rejected("unauthorized: bad credentials".into()).into());
        }
        let mut inner = self.inner.lock().unwrap();
        let cleared_session = inner.registries.get(registry).is_some_and(|e| e.3);
        inner.registries.insert(
            registry.to_string(),
            (username.to_string(), password.to_string(), true, false),
        );
        Ok(crate::registries::LoginOutcome { cleared_session })
    }

    pub fn registry_logout(&self, registry: &str) -> Result<(), AppError> {
        match self.inner.lock().unwrap().registries.remove(registry) {
            Some(_) => Ok(()),
            None => Err(crate::registries::RegistryError::Validation(format!(
                "Not logged in to '{registry}'."
            ))
            .into()),
        }
    }

    pub fn registry_make_permanent(&self, registry: &str) -> Result<(), AppError> {
        let mut inner = self.inner.lock().unwrap();
        match inner.registries.get_mut(registry) {
            Some(entry) if entry.3 => {
                entry.2 = true;
                entry.3 = false;
                Ok(())
            }
            _ => Err(crate::registries::RegistryError::Validation(format!(
                "There's no session-only login for '{registry}'."
            ))
            .into()),
        }
    }

    pub fn write_unit(&self, file_name: &str, contents: &str) -> Result<(), AppError> {
        writer::validate_structure(file_name, contents)?;
        self.with_unit(file_name, |units, at| units[at].2 = contents.to_string())
    }

    pub fn move_unit(&self, file_name: &str, group: &str) -> Result<(), AppError> {
        let group = group.trim();
        if !naming::valid_group(group) {
            return Err(QuadletError::Validation(format!("invalid group '{group}'")).into());
        }
        self.with_unit(file_name, |units, at| units[at].0 = group.to_string())
    }

    pub fn delete_unit(&self, file_name: &str) -> Result<(), AppError> {
        self.with_unit(file_name, |units, at| {
            units.remove(at);
        })
    }
}
