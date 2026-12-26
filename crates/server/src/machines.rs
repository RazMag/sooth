//! All machines, by name.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use futures_util::future::join_all;
use host::{Follower, Machine};

use crate::error::ApiError;
use crate::types::{ErrorCode, UnitUsage, Usage};
use crate::{App, Config, MachineId};

#[derive(Debug)]
pub struct Machines(BTreeMap<MachineId, Machine>);

impl Machines {
    /// Begins to connect to all of them at once. Has to be called inside a
    /// tokio runtime.
    pub fn start(config: &Config) -> anyhow::Result<Self> {
        let machines = config.machines()?.into_iter();
        Ok(Self(
            machines
                .map(|(id, files)| (id, Machine::start(files)))
                .collect(),
        ))
    }

    /// The one a request is about.
    pub(crate) fn find(&self, id: &str) -> Result<&Machine, ApiError> {
        self.0.get(id).ok_or_else(|| {
            let message = format!("there is no machine called {id}");
            ApiError::new(ErrorCode::NotFound, message)
        })
    }

    pub(crate) fn follow(&self) -> Vec<(MachineId, Follower)> {
        let follow = |(id, machine): (&MachineId, &Machine)| (id.clone(), machine.follow());
        self.0.iter().map(follow).collect()
    }

    pub async fn stop(self) {
        join_all(self.0.into_values().map(Machine::stop)).await;
    }
}

/// `POST /api/machines/{machine}/retry`: connects now, and answers when that has
/// worked or failed. Which of the two is in the event stream, like everything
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
