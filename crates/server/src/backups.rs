//! Backups of volumes. Which there are is read from the machine each time, because the
//! files are the only list.

use std::sync::{Arc, PoisonError, RwLock};

use axum::Extension;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use futures_util::stream;
use host::backups::{BackupError, Job, Step, is_backup_name, is_volume_name};
use tokio::sync::{Mutex, mpsc};

use crate::App;
use crate::api::Json;
use crate::auth::Session;
use crate::beside::bad;
use crate::config::is_folder;
use crate::error::ApiError;
use crate::events::respond;
use crate::machines::One;
use crate::types::{
    AfterProblem, BackUp, BackupEvent, BackupFile, BackupFolder, BackupStep, Backups, ErrorBody,
    ErrorCode, Restore, VolumeSize,
};
use crate::units::change;

/// Where a machine's backups are, and whose turn it is.
#[derive(Debug, Default)]
pub(crate) struct Place {
    /// Empty for the usual folder.
    folder: RwLock<String>,
    /// Two at once could start a container that the other has stopped.
    turn: Mutex<()>,
}

impl Place {
    pub(crate) fn new(folder: String) -> Self {
        Self {
            folder: RwLock::new(folder),
            turn: Mutex::default(),
        }
    }

    fn folder(&self) -> String {
        let folder = self.folder.read();
        folder.unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub(crate) fn set(&self, folder: String) {
        *self.folder.write().unwrap_or_else(PoisonError::into_inner) = folder;
    }
}

/// Backs up or restores, when nothing else of that kind is done on the machine any more.
/// Answers with the files it has made.
pub(crate) async fn back_up(
    one: &One,
    job: &Job,
    say: impl Fn(Option<Step>),
) -> Result<Vec<String>, BackupError> {
    let _turn = match one.backups.turn.try_lock() {
        Ok(turn) => turn,
        Err(_) => {
            say(None);
            one.backups.turn.lock().await
        }
    };
    let folder = one.backups.folder();
    let say = |step| say(Some(step));
    one.machine.back_up(&folder, job, say).await
}

pub(crate) fn volumes(names: &[String]) -> Result<(), ApiError> {
    match names.iter().find(|name| !is_volume_name(name)) {
        Some(name) => Err(bad(format!("\"{name}\" isn't the name of a volume"))),
        None => Ok(()),
    }
}

fn backup(file: &str) -> Result<(), ApiError> {
    let is_it = is_backup_name(file);
    is_it
        .then_some(())
        .ok_or_else(|| bad(format!("\"{file}\" isn't the name of a backup")))
}

/// `GET /api/machines/{machine}/backups`: those in its folder.
pub(crate) async fn read(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<axum::Json<Backups>, ApiError> {
    let one = app.machines.one(&id)?;
    let folder = one.backups.folder();
    let found = one.machine.transport()?.backups(&folder).await?;
    Ok(axum::Json(Backups {
        folder: found.folder,
        chosen: !folder.is_empty(),
        problem: found.problem,
        free: found.free,
        running: found.running,
        files: found.files.into_iter().map(Into::into).collect(),
    }))
}

/// `POST /api/machines/{machine}/backups`: copies these volumes, and stops who uses them
/// meanwhile. An event stream says how far it is. All of it is also finished if the
/// browser goes away.
pub(crate) async fn make(
    State(app): State<Arc<App>>,
    Extension(session): Extension<Arc<Session>>,
    Path(id): Path<String>,
    Json(BackUp { volumes: names }): Json<BackUp>,
) -> Result<Response, ApiError> {
    volumes(&names)?;
    if names.is_empty() {
        return Err(bad("there is no volume to back up"));
    }
    let one = app.machines.one(&id)?;
    let job = Job::BackUp { volumes: names };
    Ok(begin(&app, session, id, one, job))
}

/// `POST /api/machines/{machine}/backups/restore`: puts what is in a backup in the place of
/// what is in its volume. The answer is like that of [`make`].
pub(crate) async fn restore(
    State(app): State<Arc<App>>,
    Extension(session): Extension<Arc<Session>>,
    Path(id): Path<String>,
    Json(Restore { file, first }): Json<Restore>,
) -> Result<Response, ApiError> {
    backup(&file)?;
    let one = app.machines.one(&id)?;
    Ok(begin(&app, session, id, one, Job::Restore { file, first }))
}

fn begin(app: &App, session: Arc<Session>, id: String, one: One, job: Job) -> Response {
    let (send, receive) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let say = |event| {
            // Nobody may be listening any more.
            let _ = send.send(event);
        };
        let done = back_up(&one, &job, |step| say(step.into())).await;
        match done {
            Ok(files) => {
                tracing::info!(machine = %id, ?job, ?files, "backups: done");
                say(BackupEvent {
                    files,
                    ..BackupEvent::at(BackupStep::Done)
                });
            }
            Err(why) => {
                tracing::warn!(machine = %id, ?job, %why, "backups: didn't work");
                say(BackupEvent {
                    after: Some(AfterProblem::from(&why)),
                    problem: Some(ErrorBody::from(ApiError::from(why))),
                    ..BackupEvent::at(BackupStep::Done)
                });
            }
        }
    });
    let events = stream::unfold(receive, async |mut receive| {
        Some((receive.recv().await?, receive))
    });
    respond(app, session, events)
}

/// `DELETE /api/machines/{machine}/backups`: one of them. Nobody else ever does that.
pub(crate) async fn remove(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Json(BackupFile { file }): Json<BackupFile>,
) -> Result<StatusCode, ApiError> {
    backup(&file)?;
    let one = app.machines.one(&id)?;
    let subject = file.clone();
    let work = async move {
        let transport = one.machine.transport()?;
        Ok(transport
            .remove_backup(&one.backups.folder(), &file)
            .await?)
    };
    change(&app, id, "remove backup", subject, work).await
}

/// `PUT /api/machines/{machine}/backups/folder`: another folder from now on. What is in
/// the old one stays there.
pub(crate) async fn set_folder(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Json(BackupFolder { folder }): Json<BackupFolder>,
) -> Result<StatusCode, ApiError> {
    if let Some(folder) = folder.as_deref()
        && !is_folder(folder)
    {
        let message = "the full path of a folder is needed, such as /mnt/disk/backups";
        return Err(bad(message));
    }
    let one = app.machines.one(&id)?;
    let work = {
        let (app, id) = (app.clone(), id.clone());
        async move {
            if let Some(folder) = &folder {
                one.machine.transport()?.prepare_backups(folder).await?;
            }
            app.machines.set_backups(&id, folder).await
        }
    };
    change(&app, id.clone(), "change backup folder", id, work).await
}

/// `GET /api/machines/{machine}/volumes/{volume}/size`: how much is in it. This can take
/// a while, so it's only for one that someone looks at.
pub(crate) async fn size(
    State(app): State<Arc<App>>,
    Path((id, volume)): Path<(String, String)>,
) -> Result<axum::Json<VolumeSize>, ApiError> {
    let names = [volume];
    volumes(&names)?;
    let machine = app.machines.find(&id)?;
    let size = machine.transport()?.volume_size(&names[0]).await?;
    Ok(axum::Json(VolumeSize { size }))
}

impl From<BackupError> for ApiError {
    fn from(error: BackupError) -> Self {
        match error {
            BackupError::Other(why) | BackupError::Lost(why) => why.into(),
            BackupError::NotStarted(why) => Self::new(ErrorCode::UnitFailed, why),
            BackupError::Refused(why) | BackupError::NotWhole(why) => {
                Self::new(ErrorCode::Machine, why)
            }
        }
    }
}
