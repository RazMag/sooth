//! All machines, by name.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use futures_util::future::join_all;
use host::{Follower, Machine};

use crate::error::ApiError;
use crate::types::ErrorCode;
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
