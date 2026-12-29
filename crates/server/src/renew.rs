//! Getting the newest build of an image now, for the containers someone has chosen. The
//! tag stays: another one is what `switch` is for.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Extension;
use axum::extract::{Path, State};
use axum::response::Response;
use futures_util::stream;
use host::systemd::{Action, Active, UnitState};
use quadlet::image::ImageRef;
use tokio::sync::mpsc;

use crate::App;
use crate::api::Json;
use crate::auth::Session;
use crate::beside::bad;
use crate::error::ApiError;
use crate::events::respond;
use crate::types::{ErrorBody, ErrorCode, RenewEvent, RenewRequest, RenewStep, UnitName};
use crate::units::find;
use crate::updates::has_variables;

/// `POST /api/updates/renew`: downloads the image of each container, and restarts those
/// that run an older one. An event stream says for each how far it is. All of it is also
/// finished if the browser goes away.
///
/// A machine's containers come one after the other, since each can be a large download.
pub(crate) async fn renew(
    State(app): State<Arc<App>>,
    Extension(session): Extension<Arc<Session>>,
    Json(RenewRequest { units }): Json<RenewRequest>,
) -> Response {
    let mut by_machine: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for UnitName { machine, file } in units {
        by_machine.entry(machine).or_default().push(file);
    }
    let (send, receive) = mpsc::unbounded_channel();
    for (machine, files) in by_machine {
        let (app, send) = (app.clone(), send.clone());
        tokio::spawn(async move {
            let mut before = BTreeMap::new();
            for file in files {
                let say = |step, problem| {
                    // Nobody may be listening any more.
                    let _ = send.send(RenewEvent {
                        machine: machine.clone(),
                        file: file.clone(),
                        step,
                        problem,
                    });
                };
                match renew_one(&app, &machine, &file, &mut before, |step| say(step, None)).await {
                    Ok(step) => {
                        tracing::info!(%machine, %file, ?step, "looked for a new image");
                        say(step, None);
                    }
                    Err((step, why)) => {
                        let problem = why.message();
                        tracing::warn!(%machine, %file, ?step, problem, "not updated");
                        say(step, Some(ErrorBody::from(why)));
                    }
                }
            }
        });
    }
    drop(send);
    let events = stream::unfold(receive, async |mut receive| {
        Some((receive.recv().await?, receive))
    });
    respond(&app, session, events)
}

/// Says how it ended, or else what went wrong and at which step. `before` has the ids of
/// the images as they were at first: several containers can have the same one.
async fn renew_one(
    app: &App,
    machine: &str,
    file: &str,
    before: &mut BTreeMap<String, Option<String>>,
    say: impl Fn(RenewStep),
) -> Result<RenewStep, (RenewStep, ApiError)> {
    say(RenewStep::Downloading);
    let look = async {
        let (machine, live) = find(app, &Path((machine.to_string(), file.to_string())))?;
        let image = live.image.as_ref();
        let image = image.ok_or_else(|| bad(format!("{file} has no image")))?;
        can_be_renewed(&image.name, image.from.is_some())?;
        let transport = machine.transport()?;
        let old = match before.get(&image.name) {
            Some(old) => old.clone(),
            None => transport.image_id(&image.name).await?,
        };
        before.insert(image.name.clone(), old.clone());
        let new = transport.pull(&image.name).await?;
        let running = transport.running_images().await?;
        let running = running.get(live.service.as_str()).map(|r| r.id.clone());
        // It can have been stopped during the download.
        let snapshot = machine.snapshot();
        let state = snapshot.units.get(&live.unit.name);
        let state = state.and_then(|live| live.state.clone());
        let next = next(state.as_ref(), running.as_deref(), old.as_deref(), &new);
        Ok((machine, live, next))
    };
    let (machine, live, next) = look.await.map_err(|why| (RenewStep::Downloading, why))?;
    if next != RenewStep::Restarting {
        return Ok(next);
    }
    say(RenewStep::Restarting);
    let restart = async {
        let done = machine
            .systemd()?
            .act(&live.service, Action::Restart)
            .await?;
        match done.problem {
            None => Ok(RenewStep::Updated),
            Some(problem) => Err(ApiError::new(ErrorCode::UnitFailed, problem)),
        }
    };
    restart.await.map_err(|why| (RenewStep::Restarting, why))
}

fn can_be_renewed(name: &str, is_known: bool) -> Result<(), ApiError> {
    if has_variables(name) {
        return Err(bad(format!("only podman can fill in {name}")));
    }
    let image = ImageRef::parse(name).filter(|image| is_known && !image.is_local());
    let image = image.ok_or_else(|| bad(format!("{name} comes from no registry")))?;
    if image.digest.is_some() {
        return Err(bad(format!("{name} is only ever this one image")));
    }
    Ok(())
}

/// What to do once the image is there.
fn next(
    state: Option<&UnitState>,
    running: Option<&str>,
    old: Option<&str>,
    new: &str,
) -> RenewStep {
    let is_new = old != Some(new);
    let restarts = match state.map(|state| state.active) {
        // Whatever the tag stood for before: this is what it really runs. Without a
        // container it's a job that is done.
        Some(Active::Active | Active::Reloading) => running.is_some_and(|id| id != new),
        // Maybe the new one works.
        Some(Active::Failed) => is_new,
        Some(Active::Activating) => {
            is_new && state.is_some_and(|state| state.sub.starts_with("auto-restart"))
        }
        _ => false,
    };
    if restarts {
        RenewStep::Restarting
    } else if is_new && running != Some(new) {
        RenewStep::Ready
    } else {
        RenewStep::NothingNew
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restarts_only_what_runs_an_older_one() {
        use RenewStep::{NothingNew, Ready, Restarting};
        let state = |active, sub: &str| UnitState {
            active,
            sub: sub.to_string(),
            loaded: true,
        };
        let up = state(Active::Active, "running");
        let job = state(Active::Active, "exited");
        let down = state(Active::Inactive, "dead");
        let failed = state(Active::Failed, "failed");
        let trying = state(Active::Activating, "auto-restart");
        let starting = state(Active::Activating, "start");
        for (state, running, old, expected) in [
            (&up, Some("new"), Some("new"), NothingNew),
            (&up, Some("old"), Some("old"), Restarting),
            // Downloaded some time ago, but never used.
            (&up, Some("old"), Some("new"), Restarting),
            // Another container has just brought it.
            (&up, Some("new"), Some("old"), NothingNew),
            (&job, None, Some("old"), Ready),
            (&down, None, Some("old"), Ready),
            (&down, None, None, Ready),
            (&down, None, Some("new"), NothingNew),
            (&failed, None, Some("old"), Restarting),
            (&failed, None, Some("new"), NothingNew),
            (&trying, None, Some("old"), Restarting),
            (&starting, None, Some("old"), Ready),
        ] {
            let found = next(Some(state), running, old, "new");
            assert_eq!(found, expected, "{state:?} {running:?} {old:?}");
        }
    }

    #[test]
    fn some_have_nothing_to_download() {
        assert!(can_be_renewed("docker.io/library/caddy:2", true).is_ok());
        assert!(can_be_renewed("caddy", true).is_ok());
        for (name, known) in [
            ("localhost/mine:1", true),
            ("docker.io/library/caddy:2", false),
            ("quay.io/x:${TAG}", true),
            (
                "quay.io/x@sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                true,
            ),
        ] {
            assert!(can_be_renewed(name, known).is_err(), "{name}");
        }
    }
}
