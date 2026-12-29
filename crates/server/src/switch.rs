//! Switching containers to another version, on several machines at once.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use axum::Extension;
use axum::extract::{Path, State};
use axum::response::Response;
use futures_util::{StreamExt, stream};
use host::Machine;
use host::backups::Job;
use host::files::FilePath;
use host::model::{LiveUnit, Snapshot};
use host::systemd::{Action, Active};
use quadlet::FileName;
use sync::setup::repository;
use tokio::sync::{Barrier, mpsc};

use crate::App;
use crate::api::Json;
use crate::auth::Session;
use crate::backups::{back_up, volumes};
use crate::error::ApiError;
use crate::events::respond;
use crate::repos::{Change, Repos, Source, Target, Way};
use crate::types::{
    ErrorBody, ErrorCode, Switch, SwitchEvent, SwitchRequest, SwitchStep, UpdateSuggestion,
    WantedUpdates,
};
use crate::units::{find, revision};
use crate::updates::{full_name, suggestion};

/// `POST /api/updates/switch`: gives each container another tag, once its image is on the
/// machine, and restarts it. An event stream says for each how far it is. All of it is
/// also finished if the browser goes away.
///
/// A machine's containers come one after the other, since each can be a large download.
/// Those whose file comes from git wait for each other before anything is committed: several
/// machines can have the same file, and a commit goes to all of them.
pub(crate) async fn switch(
    State(app): State<Arc<App>>,
    Extension(session): Extension<Arc<Session>>,
    Json(SwitchRequest { switches }): Json<SwitchRequest>,
) -> Response {
    let mut by_machine: BTreeMap<String, Vec<(Switch, Option<InGit>)>> = BTreeMap::new();
    for switch in switches {
        let machine = by_machine.entry(switch.machine.clone()).or_default();
        let from_git = in_git(&app, &switch);
        machine.push((switch, from_git));
    }
    let has_git = |all: &&Vec<(Switch, Option<InGit>)>| all.iter().any(|(_, git)| git.is_some());
    let together = Arc::new(Together {
        prepared: Barrier::new(by_machine.values().filter(has_git).count()),
        failed: Mutex::default(),
    });
    let (send, receive) = mpsc::unbounded_channel();
    for switches in by_machine.into_values() {
        let (app, send, together) = (app.clone(), send.clone(), together.clone());
        tokio::spawn(async move {
            let say = |switch: &Switch, step, problem| {
                // Nobody may be listening any more.
                let _ = send.send(SwitchEvent {
                    machine: switch.machine.clone(),
                    file: switch.file.clone(),
                    step,
                    problem,
                });
            };
            let over = |switch: &Switch, done: Result<(), (SwitchStep, ApiError)>| {
                let Switch {
                    machine, file, tag, ..
                } = switch;
                match done {
                    Ok(()) => {
                        tracing::info!(%machine, %file, %tag, "switched");
                        say(switch, SwitchStep::Done, None);
                    }
                    Err((step, why)) => {
                        let problem = why.message();
                        tracing::warn!(%machine, %file, %tag, ?step, problem, "not switched");
                        say(switch, step, Some(ErrorBody::from(why)));
                    }
                }
            };
            // Several can use the same one. The first copy is of what was there before all this.
            let mut copied = BTreeSet::new();
            let (from_git, own): (Vec<_>, Vec<_>) =
                switches.into_iter().partition(|(_, git)| git.is_some());
            let any = !from_git.is_empty();
            let mut ready = Vec::new();
            for (switch, git) in from_git.into_iter().filter_map(|(s, git)| Some((s, git?))) {
                match prepare(&app, &switch, &mut copied, |step| say(&switch, step, None)).await {
                    Ok(prepared) => ready.push((switch, git, prepared)),
                    Err(why) => {
                        over(&switch, Err(why));
                        together.failed().push(git);
                    }
                }
            }
            if any {
                together.prepared.wait().await;
            }
            for (switch, git, prepared) in ready {
                let say = |step| say(&switch, step, None);
                let done = commit(&app, &switch, &git, &prepared, &together, say).await;
                over(&switch, done);
            }
            for (switch, _) in own {
                let say = |step| say(&switch, step, None);
                let done = async {
                    let prepared = prepare(&app, &switch, &mut copied, say).await?;
                    save(&prepared, say).await
                };
                over(&switch, done.await);
            }
        });
    }
    drop(send);
    let events = stream::unfold(receive, async |mut receive| {
        Some((receive.recv().await?, receive))
    });
    respond(&app, session, events)
}

/// Where the file with a container's tag comes from.
struct InGit {
    target: Target,
    /// In the repository.
    path: String,
}

fn in_git(app: &App, switch: &Switch) -> Option<InGit> {
    let (machine, live) = find(app, &Path((switch.machine.clone(), switch.file.clone()))).ok()?;
    let snapshot = machine.snapshot();
    let from = live.image.as_ref().and_then(|image| image.from.as_ref());
    let live = from
        .and_then(|from| snapshot.units.get(from))
        .unwrap_or(&live);
    let path = FilePath::of(&live.unit);
    let source = Source::of(&snapshot, path.as_str())?;
    Some(InGit {
        path: source.path(&path).ok()?,
        target: Target {
            machine: switch.machine.clone(),
            source,
        },
    })
}

/// What the machines of one request have to know of each other.
struct Together {
    /// Until then nobody commits anything.
    prepared: Barrier,
    /// Those that can't be switched.
    failed: Mutex<Vec<InGit>>,
}

impl Together {
    fn failed(&self) -> std::sync::MutexGuard<'_, Vec<InGit>> {
        self.failed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The machine that has the same file, and couldn't be prepared for a new version.
    async fn in_the_way(&self, app: &App, git: &InGit) -> Result<Option<String>, ApiError> {
        let setup = &git.target.source.setup;
        let failed: Vec<_> = {
            let failed = self.failed();
            let other = failed.iter().filter(|other| {
                let there = &other.target.source.setup;
                repository(&there.remote) == repository(&setup.remote)
                    && there.branch == setup.branch
            });
            other
                .map(|other| (other.target.machine.clone(), other.path.clone()))
                .collect()
        };
        for (machine, path) in failed {
            if app.repos.is_same(setup, &git.path, &path).await? {
                return Ok(Some(machine));
            }
        }
        Ok(None)
    }
}

struct Prepared {
    machine: Arc<Machine>,
    suggested: UpdateSuggestion,
}

type Failed = (SwitchStep, ApiError);

/// Downloads the image and backs up. If that doesn't work the quadlet is as before. `copied`
/// are the volumes that don't have to be backed up any more.
async fn prepare(
    app: &App,
    switch: &Switch,
    copied: &mut BTreeSet<String>,
    say: impl Fn(SwitchStep),
) -> Result<Prepared, Failed> {
    let Switch {
        machine,
        file,
        tag,
        hash,
        backup,
    } = switch;
    say(SwitchStep::Downloading);
    let download = async {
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
        Ok(Prepared { machine, suggested })
    };
    let prepared = download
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
    Ok(prepared)
}

/// For a file that comes from git. Its sync restarts what is up, on every machine that has it.
async fn commit(
    app: &Arc<App>,
    switch: &Switch,
    git: &InGit,
    Prepared { suggested, .. }: &Prepared,
    together: &Together,
    say: impl Fn(SwitchStep),
) -> Result<(), Failed> {
    say(SwitchStep::Saving);
    let InGit { target, path } = git;
    let setup = &target.source.setup;
    let write = async {
        if let Some(machine) = together.in_the_way(app, git).await? {
            let message = format!("{machine} uses this file too, and couldn't be prepared");
            return Err(ApiError::new(ErrorCode::InUse, message));
        }
        let written = [Change::Write {
            path: path.clone(),
            based_on: Some(revision(&suggested.hash)?),
            text: suggested.suggested.clone(),
        }];
        let name = FileName::parse(&suggested.file);
        let name = name.map_or(suggested.file.clone(), |name| name.stem().to_string());
        let message = format!("Switch {name} to {}", switch.tag);
        app.repos.commit(setup, &written, &message).await
    };
    let commit = write.await.map_err(|why| (SwitchStep::Saving, why))?;
    say(SwitchStep::Restarting);
    // Those of this request look for themselves how it went.
    Repos::pass_on(app, target, &commit).await;
    let brought = app.repos.brought_to(app, target, setup, &commit.id).await;
    match brought.map_err(|why| (SwitchStep::Restarting, why))? {
        Way::Problem(why) => {
            let why = ApiError::new(ErrorCode::UnitFailed, why.to_string());
            Err((SwitchStep::Restarting, why))
        }
        Way::There | Way::Waits => Ok(()),
    }
}

/// For a file that is only on the machine.
async fn save(
    Prepared { machine, suggested }: &Prepared,
    say: impl Fn(SwitchStep),
) -> Result<(), Failed> {
    say(SwitchStep::Saving);
    let target = FileName::parse(&suggested.file).ok();
    let write = async {
        let snapshot = machine.snapshot();
        let target = target.as_ref().and_then(|name| snapshot.units.get(name));
        let target = target.ok_or_else(|| {
            let message = format!("{} is gone", suggested.file);
            ApiError::new(ErrorCode::NotFound, message)
        })?;
        let path = FilePath::of(&target.unit);
        let based_on = revision(&suggested.hash)?;
        let saved = machine.save(&path, &suggested.suggested, Some(&based_on));
        Ok::<_, ApiError>(saved.await?)
    };
    write.await.map_err(|why| (SwitchStep::Saving, why))?;

    say(SwitchStep::Restarting);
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
