//! What a browser can ask about folders from git, besides setting them up: commits,
//! the history of a file, edits that were made on the machine, and sooth's own login.

use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use host::files::{FilePath, Revision};
use quadlet::FileName;
use sync::setup::{self, Edited};

use crate::App;
use crate::api::Json;
use crate::beside::bad;
use crate::error::ApiError;
use crate::repos::{Change, Commit, Repos, Source, Target, Way};
use crate::types::{
    Brought, Committed, EditSeen, ErrorCode, FileText, GitAccess, GitChange, InGit, LocalEdit,
    LocalEdits, LookInGit, SetGitAccess, SettleEdits, SyncFailure,
};
use crate::units::{Address, find};

/// As for actions: proxies and browsers give up on longer answers.
const PATIENCE: Duration = Duration::from_secs(45);

const NO_STORE: [(header::HeaderName, &str); 1] = [(header::CACHE_CONTROL, "no-store")];

/// Commits and pushes, then has the machine get it, and all others that use the same files. Answers after the push. All of it is
/// also finished if the browser goes away.
pub(crate) async fn commit(
    app: &Arc<App>,
    machine: String,
    source: Source,
    changes: Vec<Change>,
    message: String,
) -> Result<Response, ApiError> {
    let app = app.clone();
    let work = async move {
        let folder = &source.folder;
        let done = app.repos.commit(&source.setup, &changes, &message).await;
        match &done {
            Ok(Commit { id, .. }) => tracing::info!(%machine, %folder, commit = %id, "committed"),
            Err(why) => {
                tracing::warn!(%machine, %folder, why = why.message(), "not committed");
            }
        }
        let commit = done?;
        let mut targets = vec![Target { machine, source }];
        targets.extend(app.repos.others(&app, &targets[0], &commit).await);
        Repos::bring(&app, &targets, &commit.id);
        let targets = targets.iter().map(Into::into).collect();
        let commit = commit.id;
        Ok::<_, ApiError>(axum::Json(Committed { commit, targets }).into_response())
    };
    finished(work).await
}

/// Goes on without the browser. Without an answer in time there is none at all, because
/// nobody can say yet whether it will work.
async fn finished<T: Send + 'static>(
    work: impl Future<Output = Result<T, ApiError>> + Send + 'static,
) -> Result<T, ApiError> {
    match tokio::time::timeout(PATIENCE, tokio::spawn(work)).await {
        Ok(done) => done.map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?,
        Err(_) => {
            let message = "the git server is slow. It goes on in the background: try again later";
            Err(ApiError::new(ErrorCode::Git, message))
        }
    }
}

/// Where a file in the quadlet folder comes from.
pub(crate) fn source(app: &App, machine: &str, path: &FilePath) -> Result<Source, ApiError> {
    let snapshot = app.machines.find(machine)?.snapshot();
    let source = Source::of(&snapshot, path.as_str());
    source.ok_or_else(|| bad(format!("{path} doesn't come from git")))
}

fn source_of(app: &App, machine: &str, sync: &str) -> Result<Source, ApiError> {
    let snapshot = app.machines.find(machine)?.snapshot();
    let name = FileName::parse(sync).ok();
    let source = name.and_then(|name| Source::by_name(&snapshot, &name));
    source.ok_or_else(|| {
        let message = format!("there is no sync called {sync}");
        ApiError::new(ErrorCode::NotFound, message)
    })
}

/// `GET /api/machines/{machine}/syncs/{file}/commits/{commit}`: how bringing one to that
/// folder went, as soon as that is known. 202 if it takes longer: then it's to be asked again.
pub(crate) async fn brought(
    State(app): State<Arc<App>>,
    Path((machine, sync, commit)): Path<(String, String, String)>,
) -> Result<Response, ApiError> {
    let key = [machine, sync, commit];
    let hear = app.repos.outcome(&key);
    let mut hear = hear.ok_or_else(|| {
        let [machine, _, commit] = &key;
        let message = format!("sooth isn't bringing {commit} to {machine}");
        ApiError::new(ErrorCode::NotFound, message)
    })?;
    let done = tokio::select! {
        done = hear.wait_for(Option::is_some) => {
            done.ok().and_then(|done| Option::clone(&done))
        }
        () = tokio::time::sleep(PATIENCE) => None,
        () = app.shutdown.cancelled() => None,
    };
    match done {
        Some(Ok(way)) => {
            let waits = matches!(way, Way::Waits);
            let failure = match way {
                Way::Problem(failure) => Some(SyncFailure::from(failure)),
                Way::There | Way::Waits => None,
            };
            Ok(axum::Json(Brought { failure, waits }).into_response())
        }
        Some(Err((code, message))) => Err(ApiError::new(code, message)),
        None => Ok(StatusCode::ACCEPTED.into_response()),
    }
}

/// `POST /api/machines/{machine}/commits/look`: a file as the repository has it now, and
/// whether sooth could push a change.
pub(crate) async fn look(
    State(app): State<Arc<App>>,
    Path(machine): Path<String>,
    Json(LookInGit { path, removing }): Json<LookInGit>,
) -> Result<impl IntoResponse, ApiError> {
    let path = FilePath::parse(&path).ok_or_else(|| bad(format!("{path} can't be a file")))?;
    let source = source(&app, &machine, &path)?;
    let inside = source.path(&path)?;
    let found = finished(async move {
        let setup = &source.setup;
        let (mirror, _turn) = app.repos.turn(&setup.remote).await;
        let tip = match mirror.fetch(&setup.branch).await {
            Ok(tip) => tip,
            Err(why) => {
                return Ok(InGit {
                    reached: false,
                    file: None,
                    problem: Some(why.to_string()),
                    shared: Vec::new(),
                });
            }
        };
        let entry = mirror.entry(&tip, &inside, true).await?;
        let files = match removing {
            Some(true) => vec![inside],
            _ => vec![inside, entry.path],
        };
        let at = Target { machine, source };
        let commit = Commit { id: tip, files };
        let shared = app.repos.others(&app, &at, &commit).await;
        let text = entry.text;
        let is_podmans = path.is_quadlet() || path.is_drop_in();
        let file = text.map(|text| match is_podmans {
            true => FileText::from(&quadlet::QuadletFile::parse(&text)),
            false => FileText::env(text),
        });
        let branch = &at.source.setup.branch;
        let problem = mirror.try_push(&commit.id, branch).await.err();
        Ok(InGit {
            shared: shared.iter().map(Into::into).collect(),
            reached: true,
            file,
            problem: problem.map(|why| why.to_string()),
        })
    });
    // It can hold passwords, so no browser should keep it.
    Ok((NO_STORE, axum::Json(found.await?)))
}

/// `GET /api/machines/{machine}/units/{file}/history`: the commits that changed a
/// quadlet, newest first.
pub(crate) async fn history(
    State(app): State<Arc<App>>,
    address: Address,
) -> Result<impl IntoResponse, ApiError> {
    let (machine, live) = find(&app, &address)?;
    let path = FilePath::of(&live.unit);
    let source = source(&app, &address.0.0, &path)?;
    let inside = source.path(&path)?;
    let found = finished(async move {
        let setup = &source.setup;
        let (mirror, _turn) = app.repos.turn(&setup.remote).await;
        let tip = mirror.fetch(&setup.branch).await?;
        let real = mirror.entry(&tip, &inside, true).await?.path;
        let all = mirror.history(&tip, &real).await?;
        // Without the machine it's unknown, not wrong.
        let there = match setup::read(&machine).await {
            Ok(syncs) => syncs.into_iter().find(|found| found.file == source.sync),
            Err(_) => None,
        };
        let there = there.and_then(|found| found.state.commit);
        let missing = match &there {
            Some(there) => mirror.missing(&tip, &there.id).await.ok(),
            None => None,
        };
        let changes = all.into_iter().map(|change| GitChange {
            there: missing
                .as_ref()
                .map(|missing| !missing.contains(&change.id)),
            id: change.id,
            time: change.time * 1000,
            author: change.author,
            subject: change.subject,
            before: change.before,
            after: change.after,
        });
        Ok(changes.collect::<Vec<_>>())
    });
    Ok((NO_STORE, axum::Json(found.await?)))
}

/// `GET /api/machines/{machine}/syncs/{file}/edits`: what was changed on the machine, and
/// keeps the folder from being synced.
pub(crate) async fn edits(
    State(app): State<Arc<App>>,
    Path((id, sync)): Path<(String, String)>,
) -> Result<impl IntoResponse, ApiError> {
    let source = source_of(&app, &id, &sync)?;
    let found = finished(async move { read_edits(&app, &id, &source).await });
    Ok((NO_STORE, axum::Json(found.await?)))
}

async fn read_edits(app: &App, id: &str, source: &Source) -> Result<LocalEdits, ApiError> {
    let machine = app.machines.find(id)?;
    let syncs = setup::read(&machine).await?;
    let found = syncs.into_iter().find(|found| found.file == source.sync);
    let found = found.ok_or_else(|| bad(format!("{} is gone", source.sync)))?;
    let paths = found.record.waiting.map(|failure| failure.edited);
    let paths = paths.unwrap_or_default();
    let now = setup::edited(&machine, &source.sync, &paths).await?;
    let (mirror, _turn) = app.repos.turn(&source.setup.remote).await;
    let tip = mirror.fetch(&source.setup.branch).await?;
    let mut edits = Vec::new();
    let mut files = Vec::new();
    for (path, now) in paths.into_iter().zip(now) {
        let committed = match &found.state.commit {
            Some(there) => mirror.entry(&there.id, &path, false).await,
            None => mirror.entry(&tip, &path, false).await,
        };
        let newest = mirror.entry(&tip, &path, false).await;
        files.push(path.clone());
        let (before, newer) = match (committed, newest) {
            (Ok(old), Ok(new)) => {
                let newer = old.text != new.text;
                (old.text, newer)
            }
            // Not text, so it can't be shown either.
            _ => (None, false),
        };
        edits.push(LocalEdit {
            hash: match &now {
                Edited::Text(text) => Some(Revision::of(text).as_str().to_string()),
                _ => None,
            },
            is_text: !matches!(now, Edited::Other),
            before,
            after: match now {
                Edited::Text(text) => Some(text),
                _ => None,
            },
            newer,
            path,
        });
    }
    let at = Target {
        machine: id.to_string(),
        source: source.clone(),
    };
    let shared = app.repos.others(app, &at, &Commit { id: tip, files }).await;
    Ok(LocalEdits {
        files: edits,
        shared: shared.iter().map(Into::into).collect(),
    })
}

/// `POST /api/machines/{machine}/syncs/{file}/edits`: commits what was changed on the
/// machine, or discards it. Only what somebody has looked at.
pub(crate) async fn settle(
    State(app): State<Arc<App>>,
    Path((id, sync)): Path<(String, String)>,
    Json(SettleEdits { files, message }): Json<SettleEdits>,
) -> Result<Response, ApiError> {
    let source = source_of(&app, &id, &sync)?;
    let now = {
        let (app, id, source) = (app.clone(), id.clone(), source.clone());
        finished(async move { read_edits(&app, &id, &source).await }).await?
    };
    let mut paths = Vec::new();
    let mut changes = Vec::new();
    for LocalEdit {
        path,
        hash,
        is_text,
        before,
        after,
        ..
    } in now.files
    {
        if !files.contains(&EditSeen {
            path: path.clone(),
            hash,
        }) {
            let message = format!("{path} has changed since you looked at it");
            return Err(ApiError::new(ErrorCode::Conflict, message));
        }
        if message.is_some() && !is_text {
            return Err(bad(format!("{path} isn't text, so sooth can't commit it")));
        }
        paths.push(path.clone());
        let based_on = before.as_deref().map(Revision::of);
        changes.push(match after {
            Some(text) => Change::Write {
                path,
                based_on,
                text,
            },
            None => Change::Remove { path, based_on },
        });
    }
    if let Some(message) = message {
        return commit(&app, id, source, changes, message).await;
    }
    let machine = app.machines.find(&id)?;
    let what = source.folder.to_string();
    let work = async move {
        setup::discard(&machine, &source.sync, &paths).await?;
        Ok(setup::run(&machine, &source.sync).await?)
    };
    let done = crate::units::change(&app, id, "discard the edits", what, work).await?;
    Ok(done.into_response())
}

/// `GET /api/machines/{machine}/syncs/{file}/access`: whether sooth can push there.
pub(crate) async fn access(
    State(app): State<Arc<App>>,
    Path((id, sync)): Path<(String, String)>,
) -> Result<axum::Json<GitAccess>, ApiError> {
    let source = source_of(&app, &id, &sync)?;
    let found = finished(async move {
        let setup = source.setup;
        let (mirror, _turn) = app.repos.turn(&setup.remote).await;
        let tried = async {
            let tip = mirror.fetch(&setup.branch).await?;
            mirror.try_push(&tip, &setup.branch).await
        };
        let problem = tried.await.err().map(|why| why.to_string());
        let access = app.repos.access(&setup.remote);
        Ok(GitAccess {
            by_ssh: setup::is_ssh(&setup.remote) == Some(true),
            public_key: app.repos.public_key(&setup.remote),
            token: access.token.is_some(),
            remote: setup.remote,
            problem,
        })
    });
    Ok(axum::Json(found.await?))
}

/// `PUT /api/machines/{machine}/syncs/{file}/access`: another login for sooth. Whether it
/// works is for [`access`] to say.
pub(crate) async fn set_access(
    State(app): State<Arc<App>>,
    Path((id, sync)): Path<(String, String)>,
    Json(new): Json<SetGitAccess>,
) -> Result<StatusCode, ApiError> {
    let remote = source_of(&app, &id, &sync)?.setup.remote;
    let (_, _turn) = app.repos.turn(&remote).await;
    let by_ssh = setup::is_ssh(&remote) == Some(true);
    match new {
        SetGitAccess::Users => app.repos.forget_login(&remote)?,
        SetGitAccess::Key if by_ssh => app.repos.make_key(&remote).await?,
        SetGitAccess::Token { token } if !by_ssh => {
            let token = token.trim();
            if token.is_empty() || token.contains(char::is_control) {
                return Err(bad("that can't be a token"));
            }
            app.repos.set_token(&remote, token)?;
        }
        _ => return Err(bad("an address for ssh takes a key, any other a token")),
    }
    tracing::info!(%remote, "changed sooth's login");
    Ok(StatusCode::NO_CONTENT)
}
