//! The machine sooth itself runs on: quadlets read from disk, systemd over the
//! user D-Bus session, logs from `journalctl`.
//!
//! The write calls ([`LocalMachine::create_unit`], [`LocalMachine::write_unit`],
//! [`LocalMachine::move_unit`], [`LocalMachine::delete_unit`]) are what an agent runs for a hub. This
//! hub's own pages write through `web::core`, which adds the CSRF check,
//! Git Sync's guards and the live events around the same steps.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{Action, Facts, UnitListing, UnitRecord};
use crate::error::AppError;
use crate::health::HealthCell;
use crate::journal::{self, LogLine};
use crate::quadlet::{QuadletError, UnitKind, discovery, envfile, naming, portnotes, writer};
use crate::systemd::{Client, UnitStatus};
use crate::web::templates::overview::MachineInfo;

#[derive(Clone)]
pub struct LocalMachine {
    quadlet_dir: Arc<PathBuf>,
    systemd: Arc<Client>,
    health: HealthCell,
}

impl LocalMachine {
    pub fn new(quadlet_dir: Arc<PathBuf>, systemd: Arc<Client>, health: HealthCell) -> Self {
        Self {
            quadlet_dir,
            systemd,
            health,
        }
    }

    pub fn quadlet_dir(&self) -> &Path {
        &self.quadlet_dir
    }

    pub fn facts(&self) -> Facts {
        let info = MachineInfo::detect();
        Facts {
            hostname: info.hostname,
            arch: info.arch.to_string(),
            os: info.os,
            sooth_version: env!("CARGO_PKG_VERSION").to_string(),
            quadlet_dir: self.quadlet_dir.display().to_string(),
            health: self.health.get(),
            api_version: crate::link::API_VERSION,
        }
    }

    pub async fn units(&self, kinds: &[UnitKind]) -> Result<UnitListing, AppError> {
        let all = discovery::load_all(&self.quadlet_dir)?;
        let mut out = Vec::new();
        for unit in all.iter().filter(|u| kinds.contains(&u.kind)) {
            let status = if unit.is_template() {
                UnitStatus::not_found()
            } else {
                self.systemd.status(&unit.service_name()).await?
            };
            out.push((unit.clone(), status));
        }
        Ok((out, all))
    }

    pub async fn records(&self, kinds: &[UnitKind]) -> Result<Vec<UnitRecord>, AppError> {
        let (with_status, all) = self.units(kinds).await?;
        Ok(all
            .iter()
            .map(|u| {
                let status = with_status
                    .iter()
                    .find(|(s, _)| s.file_name == u.file_name)
                    .map(|(_, st)| st.clone());
                UnitRecord::new(u, status)
            })
            .collect())
    }

    /// The service of the quadlet named `file_name`, which must exist here --
    /// so a name from a request never reaches systemd or `journalctl` unless
    /// it's one of this machine's own units.
    fn service_of(&self, file_name: &str) -> Result<String, AppError> {
        Ok(discovery::load_by_name(&self.quadlet_dir, file_name)?.service_name())
    }

    pub async fn status(&self, file_name: &str) -> Result<UnitStatus, AppError> {
        let service = self.service_of(file_name)?;
        Ok(self.systemd.status(&service).await?)
    }

    pub async fn act(&self, file_name: &str, action: Action) -> Result<UnitStatus, AppError> {
        let service = self.service_of(file_name)?;
        match action {
            Action::Start => self.systemd.start(&service).await?,
            Action::Stop => self.systemd.stop(&service).await?,
            Action::Restart => self.systemd.restart(&service).await?,
        }
        Ok(self.systemd.status(&service).await?)
    }

    pub async fn logs(&self, file_name: &str, lines: u32) -> Result<Vec<LogLine>, AppError> {
        let service = self.service_of(file_name)?;
        Ok(journal::tail_recent(&service, lines).await?)
    }

    /// Writes a new quadlet `file_name` under `group` (blank for the root).
    /// The name must be free across the whole tree, as podman keys services
    /// off the bare file name. A Container or Build with `env` gets its
    /// environment file and a managed `EnvironmentFile=` line, as on a hub.
    pub async fn create_unit(
        &self,
        file_name: &str,
        group: &str,
        contents: &str,
        env: &[(String, String)],
    ) -> Result<(), AppError> {
        let invalid = |m: String| AppError::from(QuadletError::Validation(m));
        let kind = naming::kind_of(file_name)
            .ok_or_else(|| invalid(format!("unrecognized quadlet extension: {file_name}")))?;
        if naming::compose_file_name(naming::stem(file_name), kind)? != file_name {
            return Err(invalid(format!("bad unit file name '{file_name}'")));
        }
        if !naming::valid_group(group) {
            return Err(invalid(format!("invalid group '{group}'")));
        }
        if discovery::find_in_tree(&self.quadlet_dir, file_name).is_some() {
            return Err(invalid(format!("{file_name} already exists")));
        }
        let stem = naming::stem(file_name);
        let wants_env = matches!(kind, UnitKind::Container | UnitKind::Build);
        let contents = if wants_env {
            envfile::patch_environment_file(
                contents,
                kind.primary_section(),
                &envfile::reference_value(&self.quadlet_dir, stem),
                !env.is_empty(),
            )
        } else {
            contents.to_string()
        };
        // The environment file first, as the generator dry-run may look
        // for it; taken away again if the unit is refused.
        let sidecar_existed = envfile::path_for(&self.quadlet_dir, stem).exists();
        if wants_env {
            envfile::save(&self.quadlet_dir, stem, env)
                .map_err(|e| AppError::Internal(e.into()))?;
        }
        let rel_path = naming::compose_rel_path(group, file_name);
        if let Err(e) = writer::write_atomic(&self.quadlet_dir, &rel_path, &contents) {
            if wants_env && !sidecar_existed {
                let _ = envfile::delete(&self.quadlet_dir, stem);
            }
            return Err(e.into());
        }
        self.systemd.reload().await?;
        tracing::info!(file = %rel_path, "quadlet created for a hub");
        Ok(())
    }

    /// The environment file of the quadlet `file_name`: a Container's or
    /// Build's sidecar, nothing for other kinds.
    pub fn unit_env(&self, file_name: &str) -> Result<super::api::UnitEnv, AppError> {
        let unit = discovery::load_by_name(&self.quadlet_dir, file_name)?;
        if !matches!(unit.kind, UnitKind::Container | UnitKind::Build) {
            return Ok(super::api::UnitEnv::default());
        }
        let stem = naming::stem(file_name);
        let vars =
            envfile::load(&self.quadlet_dir, stem).map_err(|e| AppError::Internal(e.into()))?;
        Ok(super::api::UnitEnv {
            vars,
            reference: Some(envfile::reference_value(&self.quadlet_dir, stem)),
        })
    }

    /// Replaces the text of the existing quadlet `file_name`, in its group.
    pub async fn write_unit(&self, file_name: &str, contents: &str) -> Result<(), AppError> {
        let rel_path = discovery::load_by_name(&self.quadlet_dir, file_name)?.rel_path();
        writer::write_atomic(&self.quadlet_dir, &rel_path, contents)?;
        self.systemd.reload().await?;
        tracing::info!(file = %rel_path, "quadlet edited for a hub");
        Ok(())
    }

    /// Files the quadlet `file_name` under `group` (blank for the root). Its
    /// service keeps its name; a no-op when it's already there.
    pub async fn move_unit(&self, file_name: &str, group: &str) -> Result<(), AppError> {
        let group = group.trim();
        if !naming::valid_group(group) {
            return Err(QuadletError::Validation(format!(
                "invalid group '{group}': use path segments of letters, digits, '_', '-', '.'; no '..'"
            ))
            .into());
        }
        let unit = discovery::load_by_name(&self.quadlet_dir, file_name)?;
        if unit.group == group {
            return Ok(());
        }
        let to_rel = naming::compose_rel_path(group, file_name);
        writer::move_file(&self.quadlet_dir, &unit.rel_path(), &to_rel)?;
        self.systemd.reload().await?;
        tracing::info!(file = file_name, from = %unit.group, to = group, "quadlet moved for a hub");
        Ok(())
    }

    /// Deletes the quadlet `file_name`, with its port notes and its
    /// environment file if it has one.
    pub async fn delete_unit(&self, file_name: &str) -> Result<(), AppError> {
        let unit = discovery::load_by_name(&self.quadlet_dir, file_name)?;
        let rel_path = unit.rel_path();
        writer::delete(&self.quadlet_dir, &rel_path)?;
        // Both best-effort: a leftover is harmless, just inherited by a
        // later unit of the same name.
        if let Err(e) = portnotes::update(&self.quadlet_dir, |notes| {
            notes.remove(file_name);
        }) {
            tracing::warn!(file = %rel_path, error = %e, "couldn't drop the unit's port notes");
        }
        if matches!(unit.kind, UnitKind::Container | UnitKind::Build)
            && let Err(e) = envfile::delete(&self.quadlet_dir, naming::stem(file_name))
        {
            tracing::warn!(file = %rel_path, error = %e, "couldn't remove the env file");
        }
        self.systemd.reload().await?;
        tracing::info!(file = %rel_path, "quadlet deleted for a hub");
        Ok(())
    }
}
