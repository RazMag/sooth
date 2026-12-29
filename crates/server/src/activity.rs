//! What happened on a machine lately. Nothing of it is kept: it's read from the journal,
//! from what podman's updates did, and from what the syncs brought.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use host::activity::{self, What};
use host::model::Snapshot;
use host::updates::{Done, LastRun};
use quadlet::UnitKind;
use sync::setup::{self, Found};

use crate::App;
use crate::error::ApiError;
use crate::types::{Happened, Happening};

/// So many of the newest.
const MOST: usize = 100;
/// In milliseconds. Podman says what an update did once it's over, so the restart that
/// belongs to it was a while before.
const UPDATING: u64 = 15 * 60 * 1000;

/// `GET /api/machines/{machine}/activity`: the newest first.
pub(crate) async fn read(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<Json<Vec<Happened>>, ApiError> {
    let machine = app.machines.find(&id)?;
    let transport = machine.transport()?;
    let snapshot = machine.snapshot();
    let services: Vec<_> = apps(&snapshot).map(|(service, _)| service).collect();
    let (events, updates, syncs) = tokio::try_join!(
        transport.activity(&services),
        transport.last_update_run(),
        setup::read(&machine),
    )?;
    Ok(Json(together(&snapshot, events, updates, &syncs)))
}

/// What runs something. What syncs a folder does so every few minutes.
fn apps(snapshot: &Snapshot) -> impl Iterator<Item = (&quadlet::ServiceName, String)> {
    let syncs: Vec<_> = snapshot.syncs().map(|(live, _)| &live.unit.name).collect();
    let units = snapshot.units.values().filter(move |live| {
        let runs = matches!(live.unit.kind(), UnitKind::Container | UnitKind::Kube);
        runs && !syncs.contains(&&live.unit.name)
    });
    units.map(|live| (&live.service, live.unit.name.to_string()))
}

fn together(
    snapshot: &Snapshot,
    events: Vec<activity::Event>,
    updates: Option<LastRun>,
    syncs: &[Found],
) -> Vec<Happened> {
    let files: BTreeMap<&str, String> =
        apps(snapshot).map(|(s, file)| (s.as_str(), file)).collect();
    let mut all: Vec<Happened> = Vec::new();
    for event in events {
        let Some(name) = files.get(event.service.as_str()) else {
            continue;
        };
        all.push(Happened {
            at: event.at / 1000,
            what: event.what.into(),
            name: name.clone(),
            times: event.times,
            again: event.again,
            detail: event.result,
        });
    }
    if let Some(LastRun { at, updates }) = updates {
        let at = at / 1000;
        for update in updates.all {
            let what = match update.done {
                Done::Updated => Happening::Updated,
                Done::RolledBack => Happening::WentBack,
                Done::Nothing | Done::Waiting | Done::Failed => continue,
            };
            let Some(name) = files.get(update.service.as_str()) else {
                continue;
            };
            let restart = all.iter().rposition(|one| {
                let near = one.at <= at && at - one.at < UPDATING;
                one.name == *name && one.what == Happening::Restarted && near
            });
            if let Some(restart) = restart {
                all.remove(restart);
            }
            all.push(Happened {
                at,
                what,
                name: name.clone(),
                times: 1,
                again: false,
                detail: Some(update.image),
            });
        }
    }
    all.extend(syncs.iter().filter_map(|sync| {
        let commit = sync.state.commit.as_ref()?;
        Some(Happened {
            at: sync.state.since * 1000,
            what: Happening::Synced,
            name: sync.folder.to_string(),
            times: 1,
            again: false,
            detail: Some(commit.subject.clone()),
        })
    }));
    all.sort_by_key(|one| std::cmp::Reverse(one.at));
    all.truncate(MOST);
    all
}

impl From<What> for Happening {
    fn from(what: What) -> Self {
        match what {
            What::Started => Self::Started,
            What::Stopped => Self::Stopped,
            What::Restarted => Self::Restarted,
            What::Finished => Self::Finished,
            What::Failed => Self::Failed,
        }
    }
}

#[cfg(test)]
mod tests {
    use host::updates::{Update, Updates};
    use quadlet::ServiceName;

    use super::*;
    use crate::testing::snapshot;

    #[test]
    fn an_update_stands_for_its_restart() {
        let s = snapshot(&[
            ("", "web.container", "[Container]\n"),
            ("", "db.container", "[Container]\n"),
            ("", "data.volume", "[Volume]\n"),
        ]);
        let minute = 60 * 1_000_000;
        let event = |service: &str, what, at| activity::Event {
            service: ServiceName::parse(service).unwrap(),
            what,
            at: at * minute,
            times: 1,
            result: None,
            again: false,
        };
        let events = vec![
            event("web.service", What::Started, 1),
            event("web.service", What::Restarted, 100),
            event("db.service", What::Restarted, 101),
            event("other.service", What::Started, 101),
        ];
        let update = |service: &str, done| Update {
            service: service.to_string(),
            image: "x:1".to_string(),
            done,
        };
        let run = LastRun {
            at: 102 * minute,
            updates: Updates {
                all: vec![
                    update("web.service", Done::Updated),
                    update("db.service", Done::Nothing),
                ],
                problem: None,
            },
        };
        let all = together(&s, events, Some(run), &[]);
        let told: Vec<_> = all
            .iter()
            .map(|one| (one.name.as_str(), one.what))
            .collect();
        let expected = [
            ("web.container", Happening::Updated),
            ("db.container", Happening::Restarted),
            ("web.container", Happening::Started),
        ];
        assert_eq!(told, expected);
        assert_eq!(all[0].at, 102 * 60 * 1000);
    }
}
