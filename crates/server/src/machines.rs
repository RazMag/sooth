//! All machines, by name.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, bail, ensure};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use futures_util::future::join_all;
use host::files::Files;
use host::{Machine, SshHost, Transport};
use tokio::sync::{Mutex, watch};

use crate::api::Json;
use crate::backups::Place;
use crate::error::ApiError;
use crate::types::{AddMachine, ErrorCode, UnitUsage, Usage};
use crate::units::change;
use crate::updates::Found;
use crate::{App, Config, MachineConfig, MachineId, config_file, ssh};

/// A machine and how to get there.
#[derive(Debug, Clone)]
pub(crate) struct One {
    pub machine: Arc<Machine>,
    /// What to give `ssh`. `None` for the one sooth runs on.
    pub ssh: Option<String>,
    pub updates: Arc<Found>,
    pub backups: Arc<Place>,
}

pub(crate) type List = BTreeMap<MachineId, One>;

#[derive(Debug)]
pub struct Machines {
    list: watch::Sender<List>,
    /// The file they are written to.
    config: PathBuf,
    /// Held while the list changes, so that changes come one after the other.
    changing: Mutex<()>,
}

impl Machines {
    /// Begins to connect to all of them at once. Has to be called inside a
    /// tokio runtime.
    pub fn start(config: &Config) -> anyhow::Result<Self> {
        let machines = config.machines()?.into_iter();
        let list = machines.map(|found| {
            let one = One {
                machine: Arc::new(Machine::start(found.files)),
                ssh: found.ssh.map(|host| host.to_string()),
                updates: Arc::default(),
                backups: Arc::new(Place::new(found.backups)),
            };
            (found.id, one)
        });
        Ok(Self {
            list: watch::Sender::new(list.collect()),
            config: config.path.clone(),
            changing: Mutex::new(()),
        })
    }

    /// The one a request is about.
    pub(crate) fn find(&self, id: &str) -> Result<Arc<Machine>, ApiError> {
        Ok(self.one(id)?.machine)
    }

    /// The same, with all that sooth knows about it.
    pub(crate) fn one(&self, id: &str) -> Result<One, ApiError> {
        let found = self.list.borrow().get(id).cloned();
        found.ok_or_else(|| {
            let message = format!("there is no machine called {id}");
            ApiError::new(ErrorCode::NotFound, message)
        })
    }

    /// All of them, and which there are later.
    pub(crate) fn list(&self) -> watch::Receiver<List> {
        self.list.subscribe()
    }

    /// Writes it to the config and begins to connect.
    async fn add(&self, new: MachineConfig, host: SshHost) -> Result<(), ApiError> {
        let _changing = self.changing.lock().await;
        let exists = |message: String| Err(ApiError::new(ErrorCode::Exists, message));
        for (id, one) in self.list.borrow().iter() {
            if *id == new.name {
                return exists(format!("there is a machine called {id} already"));
            }
            if one.ssh.as_ref() == Some(&new.ssh) {
                return exists(format!("{} is there already, as {id}", new.ssh));
            }
        }
        let files = Files::new(Transport::ssh(host)?);
        let (name, ssh) = (new.name.clone(), new.ssh.clone());
        self.write(move |text| {
            let has = |machines: &[MachineConfig]| machines.iter().any(|m| m.name == new.name);
            if has(&Config::machines_in(text)?) {
                bail!("it has a machine called {} already", new.name);
            }
            let text = config_file::with(text, &new)?;
            // Which could make another machine out of it, or none.
            ensure!(has(&Config::machines_in(&text)?), OVERRIDDEN);
            Ok(text)
        })
        .await?;
        let one = One {
            machine: Arc::new(Machine::start(files)),
            ssh: Some(ssh),
            updates: Arc::default(),
            backups: Arc::default(),
        };
        self.list.send_modify(|list| {
            list.insert(name, one);
        });
        Ok(())
    }

    /// Forgets it. On the machine nothing changes.
    async fn remove(&self, id: &str) -> Result<(), ApiError> {
        let _changing = self.changing.lock().await;
        self.find(id)?;
        let name = MachineId::try_from(id.to_string());
        let name = name.map_err(|e| ApiError::new(ErrorCode::BadRequest, e))?;
        if name == MachineId::local() {
            let message = "sooth runs on this machine, so it can't be removed";
            return Err(ApiError::new(ErrorCode::BadRequest, message));
        }
        self.write(move |text| {
            let text = config_file::without(text, &name)?;
            let left = Config::machines_in(&text)?;
            ensure!(left.iter().all(|m| m.name != name), OVERRIDDEN);
            Ok(text)
        })
        .await?;
        let mut gone = None;
        self.list.send_modify(|list| gone = list.remove(id));
        if let Some(one) = gone {
            one.machine.stop().await;
        }
        Ok(())
    }

    /// Writes to the config where a machine's backups are, and goes by it from now on.
    /// `None` is the usual folder.
    pub(crate) async fn set_backups(
        &self,
        id: &str,
        folder: Option<String>,
    ) -> Result<(), ApiError> {
        let _changing = self.changing.lock().await;
        let one = self.one(id)?;
        let name = MachineId::try_from(id.to_string());
        let name = name.map_err(|e| ApiError::new(ErrorCode::BadRequest, e))?;
        let new = folder.clone();
        self.write(move |text| {
            let text = config_file::with_backups(text, &name, new.as_deref())?;
            ensure!(
                Config::backups_in(&text, &name)? == new,
                "a variable that begins with SOOTH_ says where the backups are"
            );
            Ok(text)
        })
        .await?;
        one.backups.set(folder.unwrap_or_default());
        Ok(())
    }

    /// Changes something else in the config. `check` gets what sooth would start with then,
    /// which a variable can decide too.
    pub(crate) async fn configure(
        &self,
        change: impl FnOnce(&str) -> anyhow::Result<String> + Send + 'static,
        check: impl FnOnce(&Config) -> bool + Send + 'static,
    ) -> Result<(), ApiError> {
        let _changing = self.changing.lock().await;
        self.write(move |text| {
            let text = change(text)?;
            ensure!(
                check(&Config::of(&text)?),
                "a variable that begins with SOOTH_ decides this"
            );
            Ok(text)
        })
        .await
    }

    async fn write(
        &self,
        change: impl FnOnce(&str) -> anyhow::Result<String> + Send + 'static,
    ) -> Result<(), ApiError> {
        let path = self.config.clone();
        let write = move || {
            let old = config_file::read(&path)?;
            let new = change(&old).with_context(|| format!("can't change {}", path.display()))?;
            if new == old {
                return Ok(());
            }
            config_file::write(&path, &new)
        };
        let written = tokio::task::spawn_blocking(write).await;
        let written = written.map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
        written.map_err(|e| ApiError::new(ErrorCode::Internal, format!("{e:#}")))
    }

    pub async fn stop(&self) {
        let all: Vec<_> = self.list.borrow().values().cloned().collect();
        join_all(all.iter().map(|one| one.machine.stop())).await;
    }
}

const OVERRIDDEN: &str = "the variable SOOTH_MACHINES says which machines there are";

/// `POST /api/machines`: adds one, whether or not it can be reached now. Answers
/// as soon as it's in the config; the event stream shows the rest.
pub(crate) async fn add(
    State(app): State<Arc<App>>,
    Json(AddMachine { name, ssh }): Json<AddMachine>,
) -> Result<StatusCode, ApiError> {
    let host = ssh::host(&ssh)?;
    let name = MachineId::try_from(name).map_err(|e| ApiError::new(ErrorCode::BadRequest, e))?;
    let new = MachineConfig {
        name,
        ssh,
        backups: None,
    };
    let id = new.name.to_string();
    let work = {
        let app = app.clone();
        async move { app.machines.add(new, host).await }
    };
    change(&app, id.clone(), "add machine", id, work).await
}

/// `DELETE /api/machines/{machine}`.
pub(crate) async fn remove(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let work = {
        let (app, id) = (app.clone(), id.clone());
        async move { app.machines.remove(&id).await }
    };
    change(&app, id.clone(), "remove machine", id, work).await
}

/// `POST /api/machines/{machine}/linger`: lets its services run while nobody is
/// logged in.
pub(crate) async fn linger(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    app.machines.find(&id)?.enable_linger().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/machines/{machine}/retry`: connects now, and answers when that has
/// worked or failed. If it's connected, looks at the machine again. Which of the two is in the event stream, like everything
/// about a machine.
pub(crate) async fn retry(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let machine = app.machines.find(&id)?;
    tokio::select! {
        () = machine.retry() => {}
        () = app.shutdown.cancelled() => {}
    }
    Ok(StatusCode::NO_CONTENT)
}

/// More than fit on a screen.
const MOST: usize = 200;

/// `GET /api/machines/{machine}/usage?file=a.container&file=b.container`: what
/// these take up now. For what is on screen: each costs the machine some work,
/// so the rest beyond [`MOST`] is refused.
pub(crate) async fn usage(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Query(query): Query<Vec<(String, String)>>,
) -> Result<axum::Json<Usage>, ApiError> {
    let machine = app.machines.find(&id)?;
    let files = query.into_iter().filter(|(key, _)| key == "file");
    let files: BTreeSet<String> = files.map(|(_, file)| file).collect();
    if files.len() > MOST {
        let message = format!("no more than {MOST} at once");
        return Err(ApiError::new(ErrorCode::BadRequest, message));
    }
    let systemd = machine.systemd()?;
    let snapshot = machine.snapshot();
    let units = snapshot.units.iter();
    let asked: Vec<_> = units
        .filter(|(name, _)| files.contains(name.as_str()))
        .collect();
    let services: Vec<_> = asked.iter().map(|(_, live)| live.service.clone()).collect();
    let found = systemd.usage(&services).await?;
    let at = SystemTime::now().duration_since(UNIX_EPOCH);
    let units = asked.iter().filter_map(|(name, live)| {
        let usage = found.get(&live.service)?;
        Some(UnitUsage::new(name, usage))
    });
    Ok(axum::Json(Usage {
        at: u64::try_from(at.unwrap_or_default().as_millis()).unwrap_or(u64::MAX),
        units: units.collect(),
    }))
}
