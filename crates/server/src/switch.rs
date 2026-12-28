//! Switching containers to another version, on several machines at once.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use axum::Extension;
use axum::extract::{Path, State};
use axum::response::Response;
use futures_util::{StreamExt, stream};
use host::backups::Job;
use host::files::FilePath;
use host::model::{LiveUnit, Snapshot};
use host::systemd::{Action, Active};
use quadlet::FileName;
use tokio::sync::mpsc;

use crate::App;
use crate::api::Json;
use crate::auth::Session;
use crate::backups::{back_up, volumes};
use crate::error::ApiError;
use crate::events::respond;
use crate::repos::{Change, Source};
use crate::types::{
    ErrorBody, ErrorCode, Switch, SwitchEvent, SwitchRequest, SwitchStep, WantedUpdates,
};
use crate::units::{find, revision};
use crate::updates::{full_name, suggestion};

/// `POST /api/updates/switch`: gives each container another tag, once its image is on the
/// machine, and restarts it. An event stream says for each how far it is. All of it is
/// also finished if the browser goes away.
///
/// A machine's containers come one after the other, since each can be a large download.
pub(crate) async fn switch(
    State(app): State<Arc<App>>,
    Extension(session): Extension<Arc<Session>>,
    Json(SwitchRequest { switches }): Json<SwitchRequest>,
) -> Response {
    let mut by_machine: BTreeMap<String, Vec<Switch>> = BTreeMap::new();
    for switch in switches {
        let machine = by_machine.entry(switch.machine.clone()).or_default();
        machine.push(switch);
    }
    let (send, receive) = mpsc::unbounded_channel();
    for switches in by_machine.into_values() {
        let (app, send) = (app.clone(), send.clone());
        tokio::spawn(async move {
            // Several can use the same one. The first copy is of what was there before all this.
            let mut copied = BTreeSet::new();
            for switch in switches {
                let say = |step, problem| {
                    // Nobody may be listening any more.
                    let _ = send.send(SwitchEvent {
                        machine: switch.machine.clone(),
                        file: switch.file.clone(),
                        step,
                        problem,
                    });
                };
                let Switch {
                    machine, file, tag, ..
                } = &switch;
                match switch_one(&app, &switch, &mut copied, |step| say(step, None)).await {
                    Ok(()) => {
                        tracing::info!(%machine, %file, %tag, "switched");
                        say(SwitchStep::Done, None);
                    }
                    Err((step, why)) => {
                        let problem = why.message();
                        tracing::warn!(%machine, %file, %tag, ?step, problem, "not switched");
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

/// Or else what went wrong, and at which step. The quadlet is as before
/// if that is [`SwitchStep::Downloading`] or [`SwitchStep::BackingUp`]. `copied` are the
/// volumes that don't have to be backed up any more.
async fn switch_one(
    app: &App,
    switch: &Switch,
    copied: &mut BTreeSet<String>,
    say: impl Fn(SwitchStep),
) -> Result<(), (SwitchStep, ApiError)> {
    let Switch {
        machine,
        file,
        tag,
        hash,
        backup,
    } = switch;
    say(SwitchStep::Downloading);
    let prepare = async {
        volumes(backup)?;
        let (machine, live) = find(app, &Path((machine.clone(), file.clone())))?;
        let transport = machine.transport()?;
        let full = full_name(transport, &live).await?;
        let wanted = WantedUpdates {
            tag: Some(tag.clone()),
            auto: None,
            wait: false,
        };
        let suggested = suggestion(&machine.snapshot(), &live, &wanted, full.clone())?;
        // Nobody has seen what would be written now.
        if suggested.hash != *hash {
            let message = format!("{} was changed meanwhile", suggested.file);
            return Err(ApiError::new(ErrorCode::Conflict, message));
        }
        if let Some(image) = full {
            transport.pull(&image.with_tag(tag).to_string()).await?;
        }
        Ok((machine, suggested))
    };
    let (machine, suggested) = prepare
        .await
        .map_err(|why| (SwitchStep::Downloading, why))?;

    let left = backup.iter().filter(|name| !copied.contains(*name));
    let left: Vec<_> = left.cloned().collect();
    if !left.is_empty() {
        say(SwitchStep::BackingUp);
        let failed = |why| (SwitchStep::BackingUp, why);
        let one = app.machines.one(&switch.machine).map_err(failed)?;
        let job = Job::BackUp {
            volumes: left.clone(),
        };
        let done = back_up(&one, &job, |_| ()).await;
        done.map_err(|why| failed(why.into()))?;
        copied.extend(left);
    }

    say(SwitchStep::Saving);
    let target = FileName::parse(&suggested.file).ok();
    let write = async {
        let snapshot = machine.snapshot();
        let target = target.as_ref().and_then(|name| snapshot.units.get(name));
        let target = target.ok_or_else(|| {
            let message = format!("{} is gone", suggested.file);
            ApiError::new(ErrorCode::NotFound, message)
        })?;
        let based_on = revision(&suggested.hash)?;
        let path = FilePath::of(&target.unit);
        let Some(source) = Source::of(&snapshot, path.as_str()) else {
            let saved = machine.save(&path, &suggested.suggested, Some(&based_on));
            saved.await?;
            return Ok(None);
        };
        let written = [Change::Write {
            path: source.path(&path)?,
            based_on: Some(based_on),
            text: suggested.suggested.clone(),
        }];
        let message = format!("Switch {} to {tag}", target.unit.name.stem());
        let commit = app.repos.commit(&source.setup, &written, &message);
        Ok(Some((commit.await?, source)))
    };
    let committed = write.await.map_err(|why| (SwitchStep::Saving, why))?;

    say(SwitchStep::Restarting);
    if let Some((commit, source)) = committed {
        // Its sync restarts what is up.
        let brought = app.repos.brought_to(app, &switch.machine, &source, &commit);
        let failure = brought.await.map_err(|why| (SwitchStep::Restarting, why))?;
        return match failure {
            None => Ok(()),
            Some(why) => {
                let why = ApiError::new(ErrorCode::UnitFailed, why.to_string());
                Err((SwitchStep::Restarting, why))
            }
        };
    }
    let restart = async {
        let systemd = machine.systemd()?;
        let users = match &target {
            Some(target) => up(&machine.snapshot(), target),
            None => Vec::new(),
        };
        let restarts = users.into_iter().map(async |live: Arc<LiveUnit>| {
            let done = systemd.act(&live.service, Action::Restart).await?;
            match done.problem {
                None => Ok(()),
                Some(problem) => {
                    let message = format!("{}: {problem}", live.unit.name);
                    Err(ApiError::new(ErrorCode::UnitFailed, message))
                }
            }
        });
        let results: Vec<Result<(), ApiError>> = stream::iter(restarts)
            .buffer_unordered(AT_ONCE)
            .collect()
            .await;
        results.into_iter().collect::<Result<(), ApiError>>()
    };
    restart.await.map_err(|why| (SwitchStep::Restarting, why))
}

const AT_ONCE: usize = 4;

/// Those whose image this quadlet decides, and that are up or should be.
fn up(snapshot: &Snapshot, target: &FileName) -> Vec<Arc<LiveUnit>> {
    let up = snapshot.units.values().filter(|live| {
        let from = live.image.as_ref().and_then(|image| image.from.as_ref());
        let state = live.state.as_ref().map(|state| state.active);
        from == Some(target)
            && matches!(
                state,
                Some(Active::Active | Active::Activating | Active::Reloading | Active::Failed)
            )
    });
    up.cloned().collect()
}

#[cfg(test)]
mod tests {
    use host::systemd::UnitState;

    use super::*;
    use crate::testing::snapshot;

    #[test]
    fn restarts_who_uses_it_and_is_up() {
        let mut snapshot = snapshot(&[
            ("", "a.container", "[Container]\nImage=x.image\n"),
            ("", "b.container", "[Container]\nImage=x.image\n"),
            ("", "c.container", "[Container]\nImage=quay.io/x:1\n"),
            ("", "x.image", "[Image]\nImage=quay.io/x:1\n"),
        ]);
        for (name, active) in [
            ("a.container", Active::Active),
            ("b.container", Active::Inactive),
            ("c.container", Active::Failed),
        ] {
            let live = snapshot.units.get_mut(&FileName::parse(name).unwrap());
            Arc::make_mut(live.unwrap()).state = Some(UnitState {
                active,
                sub: String::new(),
                loaded: true,
            });
        }
        let users = |target: &str| {
            let target = FileName::parse(target).unwrap();
            let up = up(&snapshot, &target).into_iter();
            up.map(|live| live.unit.name.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(users("x.image"), ["a.container"]);
        assert_eq!(users("c.container"), ["c.container"]);
        assert!(users("b.container").is_empty());
    }
}
