//! Folders that come from git: `/api/machines/{machine}/syncs`. The machine brings
//! them up to date itself; sooth only sets that up. See `sync::setup`.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use host::syncs::folder_of;
use quadlet::{FileName, FolderPath};
use sync::setup::{self, Schedule, Setup, SetupError};

use crate::App;
use crate::api::Json;
use crate::beside::own;
use crate::error::ApiError;
use crate::types::{
    AddSync, ErrorCode, GitSync, PublicKey, RemoveSync, SetSync, SyncKey, SyncSchedule,
};
use crate::units::{change, invalid};

impl From<SetupError> for ApiError {
    fn from(error: SetupError) -> Self {
        let message = error.to_string();
        match error {
            SetupError::Change(why) => why.into(),
            SetupError::Invalid(_) => Self::new(ErrorCode::BadRequest, message),
            SetupError::Taken(_) => Self::new(ErrorCode::Exists, message),
            SetupError::Busy => Self::new(ErrorCode::InUse, message),
            SetupError::NotRun(_) => Self::new(ErrorCode::UnitFailed, message),
        }
    }
}

/// `GET /api/machines/{machine}/syncs`: read from the machine, because that is
/// where each run leaves word of how it went.
pub(crate) async fn read(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let machine = app.machines.find(&id)?;
    let syncs = setup::read(&machine).await?;
    let syncs: Vec<_> = syncs.into_iter().map(GitSync::from).collect();
    Ok(([(header::CACHE_CONTROL, "no-store")], axum::Json(syncs)))
}

fn asked_for(new: SetSync) -> Result<(Setup, Schedule), ApiError> {
    let setup = Setup::new(&new.remote, &new.branch, &new.path, new.secret.as_deref())?;
    let schedule = match new.schedule {
        SyncSchedule::Keep => Schedule::Keep,
        SyncSchedule::Never => Schedule::Never,
        SyncSchedule::Calendar { at } if at.is_empty() || at.contains(char::is_control) => {
            let message = "that isn't a time systemd knows";
            return Err(ApiError::new(ErrorCode::BadRequest, message));
        }
        SyncSchedule::Calendar { at } => Schedule::Calendar(at),
    };
    Ok((setup, schedule))
}

/// `POST /api/machines/{machine}/syncs`: a new one. It doesn't run yet.
pub(crate) async fn add(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Json(AddSync { folder, sync }): Json<AddSync>,
) -> Result<StatusCode, ApiError> {
    let folder = FolderPath::new(&folder).map_err(invalid)?;
    let (setup, schedule) = asked_for(sync)?;
    let machine = app.machines.find(&id)?;
    let subject = folder.to_string();
    let work = async move {
        setup::add(&machine, &folder, &setup, &schedule).await?;
        Ok(())
    };
    change(&app, id, "add sync", subject, work).await
}

fn is_sync(app: &App, id: &str, file: &str) -> Result<FileName, ApiError> {
    let no = || {
        ApiError::new(
            ErrorCode::NotFound,
            format!("there is no sync called {file}"),
        )
    };
    let snapshot = app.machines.find(id)?.snapshot();
    let file = FileName::parse(file).map_err(|_| no())?;
    let live = snapshot.units.get(&file);
    live.and_then(|live| folder_of(&live.whole))
        .ok_or_else(no)?;
    Ok(file)
}

/// `PUT /api/machines/{machine}/syncs/{file}`: counts from the next run on.
pub(crate) async fn set(
    State(app): State<Arc<App>>,
    Path((id, file)): Path<(String, String)>,
    Json(new): Json<SetSync>,
) -> Result<StatusCode, ApiError> {
    let name = is_sync(&app, &id, &file)?;
    let (setup, schedule) = asked_for(new)?;
    let machine = app.machines.find(&id)?;
    let work = async move { Ok(setup::change(&machine, &name, &setup, &schedule).await?) };
    change(&app, id, "change sync", file, work).await
}

/// `POST /api/machines/{machine}/syncs/{file}/run`: answers when it's over. What went
/// wrong is in [`read`], unless the sync itself couldn't begin.
pub(crate) async fn run(
    State(app): State<Arc<App>>,
    Path((id, file)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let name = is_sync(&app, &id, &file)?;
    let machine = app.machines.find(&id)?;
    let work = async move { Ok(setup::run(&machine, &name).await?) };
    change(&app, id, "sync now", file, work).await
}

/// `DELETE /api/machines/{machine}/syncs/{file}`.
pub(crate) async fn remove(
    State(app): State<Arc<App>>,
    Path((id, file)): Path<(String, String)>,
    Json(RemoveSync { containers }): Json<RemoveSync>,
) -> Result<StatusCode, ApiError> {
    let name = is_sync(&app, &id, &file)?;
    let machine = app.machines.find(&id)?;
    let snapshot = machine.snapshot();
    let live = snapshot.units.get(&name);
    let along = live.map(|live| own(&snapshot, live)).unwrap_or_default();
    let work = async move { Ok(setup::remove(&machine, &name, &along, containers).await?) };
    change(&app, id, "remove sync", file, work).await
}

/// `POST /api/machines/{machine}/syncs/key`: the half of a key that the git server
/// gets. The other one stays on the machine.
pub(crate) async fn key(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Json(SyncKey { secret, new }): Json<SyncKey>,
) -> Result<axum::Json<PublicKey>, ApiError> {
    let machine = app.machines.find(&id)?;
    let supplies = machine.snapshot().supplies.clone();
    let there = supplies.is_some_and(|s| s.secrets.iter().any(|s| s.name == secret));
    if there && new {
        let message = format!("there is a secret called {secret} already");
        return Err(ApiError::new(ErrorCode::Exists, message));
    }
    let key = match new {
        true => machine.make_key(&secret).await?,
        false => machine.public_key(&secret).await?,
    };
    if new {
        tracing::info!(machine = %id, %secret, "made a key");
    }
    Ok(axum::Json(PublicKey { key }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_asked_for() {
        let read = |schedule: &str| {
            let text = format!(
                r#"{{"folder":"media","remote":"https://a.example/b","branch":"main",
                "path":"","secret":null,"schedule":{schedule}}}"#
            );
            let AddSync { folder, sync } = serde_json::from_str(&text).unwrap();
            assert_eq!(folder, "media");
            asked_for(sync).map(|(_, schedule)| schedule)
        };
        let daily = read(r#"{"what":"calendar","at":"daily"}"#).unwrap();
        assert_eq!(daily, Schedule::Calendar("daily".to_string()));
        assert_eq!(read(r#"{"what":"never"}"#).unwrap(), Schedule::Never);
        for bad in ["", r"daily\nOnBootSec=1"] {
            assert!(read(&format!(r#"{{"what":"calendar","at":"{bad}"}}"#)).is_err());
        }
    }
}
