//! The Secrets page across machines: which secret is set, missing, not
//! needed or unknown on each machine (the presence matrix), and setting one
//! on the machines picked in the Set/Replace dialog, queued for any that
//! isn't answering (`fleet::secret_queue`). Values never come back from a
//! machine; the matrix is built from names alone.

use std::collections::{BTreeSet, HashMap, HashSet};

use futures_util::future::join_all;
use serde::{Deserialize, Serialize};

use crate::config::AppState;
use crate::error::AppError;
use crate::fleet::{Listing, REACH_TIMEOUT};
use crate::link::trust::Permission;
use crate::quadlet::{QuadletError, QuadletUnit, UnitKind, refs};
use crate::web::templates::generic::LOCAL_PLACE;
use crate::web::templates::overview::MachineInfo;

/// What one machine said: its secret names and its units, or why it
/// couldn't be asked.
pub struct Column {
    pub key: String,
    pub name: String,
    pub answer: Result<(HashSet<String>, Vec<QuadletUnit>), String>,
}

/// One secret on one machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cell {
    /// Stored there; `users` are the units there that name it.
    Set { users: Vec<String> },
    /// Not stored, but these units there need it.
    Missing { users: Vec<String> },
    /// Not stored and not needed there.
    Absent,
    /// Waiting to be set there once it answers.
    Queued,
    /// It couldn't be asked; why.
    Unknown(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    /// One per column, in column order.
    pub cells: Vec<Cell>,
}

impl Row {
    /// The machines to tick when the row's Set is opened: those missing it,
    /// or where it's set when none is missing.
    pub fn suggested(&self, columns: &[Column]) -> Vec<String> {
        let pick = |want: fn(&Cell) -> bool| -> Vec<String> {
            self.cells
                .iter()
                .zip(columns)
                .filter(|(c, _)| want(c))
                .map(|(_, col)| col.key.clone())
                .collect()
        };
        let missing = pick(|c| matches!(c, Cell::Missing { .. }));
        if missing.is_empty() {
            pick(|c| matches!(c, Cell::Set { .. }))
        } else {
            missing
        }
    }
}

/// Every secret stored or needed anywhere, by name, with its cell on each
/// machine. `queued` is `(machine key, name)`.
pub fn matrix(columns: &[Column], queued: &[(String, String)]) -> Vec<Row> {
    let mut names: BTreeSet<String> = queued.iter().map(|(_, n)| n.clone()).collect();
    for col in columns {
        if let Ok((stored, units)) = &col.answer {
            names.extend(stored.iter().cloned());
            names.extend(units.iter().flat_map(refs::secret_refs));
        }
    }
    names
        .into_iter()
        .map(|name| {
            let cells = columns
                .iter()
                .map(|col| {
                    let is_queued = queued.iter().any(|(m, n)| m == &col.key && n == &name);
                    match &col.answer {
                        Ok((stored, units)) => {
                            let users = refs::secret_consumers(&name, units);
                            if stored.contains(&name) {
                                Cell::Set { users }
                            } else if is_queued {
                                Cell::Queued
                            } else if users.is_empty() {
                                Cell::Absent
                            } else {
                                Cell::Missing { users }
                            }
                        }
                        Err(_) if is_queued => Cell::Queued,
                        Err(why) => Cell::Unknown(why.clone()),
                    }
                })
                .collect();
            Row { name, cells }
        })
        .collect()
}

fn hub_name() -> String {
    format!("{} (this hub)", MachineInfo::detect().hostname)
}

/// Every kind: a `Secret=` can only be on a container, but a listing for
/// the same kinds as the Services page is likely cached already.
fn kinds() -> &'static [UnitKind] {
    crate::web::templates::services::SPEC.kinds
}

/// Asks this hub and every machine for its secret names and units, all at
/// once. The hub's own column reuses what the page already loaded.
pub async fn columns(
    state: &AppState,
    hub_names: Option<HashSet<String>>,
    hub_units: &[QuadletUnit],
) -> Vec<Column> {
    let mut out = vec![Column {
        key: LOCAL_PLACE.to_string(),
        name: hub_name(),
        answer: hub_names
            .map(|names| (names, hub_units.to_vec()))
            .ok_or_else(|| "couldn't list podman secrets".to_string()),
    }];
    let asks = state.fleet.machines().into_iter().map(|linked| async move {
        let machine = linked.machine();
        let names = tokio::time::timeout(REACH_TIMEOUT, machine.secrets());
        let (names, listing) = tokio::join!(names, state.fleet.listing(&linked, kinds()));
        let answer = match (names, listing.units()) {
            (Ok(Ok(names)), Some((_, all))) => Ok((
                names.into_iter().map(|s| s.name).collect::<HashSet<_>>(),
                all.clone(),
            )),
            (Ok(Err(e)), _) => Err(e.user_message()),
            (Err(_), _) => Err("didn't answer in time".to_string()),
            (Ok(Ok(_)), None) => Err(match &listing {
                Listing::Unreachable { reason } | Listing::Stale { reason, .. } => reason.clone(),
                Listing::Live(_) => "no units".to_string(),
            }),
        };
        Column {
            key: linked.entry.id.clone(),
            name: linked.entry.name.clone(),
            answer,
        }
    });
    out.extend(join_all(asks).await);
    out
}

/// A machine the Set dialog can pick.
pub struct Choice {
    pub key: String,
    pub name: String,
    /// Shown beside its name ("not answering: queued until it does").
    pub note: Option<String>,
    /// Why it can't be picked.
    pub blocked: Option<String>,
}

/// This hub and every machine, for the dialog. An offline machine can be
/// picked: its value is queued.
pub fn choices(state: &AppState) -> Vec<Choice> {
    let machines = state.fleet.machines();
    if machines.is_empty() {
        return Vec::new();
    }
    let mut out = vec![Choice {
        key: LOCAL_PLACE.to_string(),
        name: hub_name(),
        note: None,
        blocked: None,
    }];
    out.extend(machines.into_iter().map(|m| {
        let id = &m.entry.id;
        let online = state.fleet.seen(id).is_some_and(|s| s.reach.is_online());
        let blocked = if m.entry.permission == Permission::ReadOnly {
            Some("read-only access".to_string())
        } else if online {
            state
                .fleet
                .version_gap(id)
                .map(|_| "another sooth version".to_string())
        } else {
            None
        };
        Choice {
            key: id.clone(),
            name: m.entry.name.clone(),
            note: (!online && blocked.is_none())
                .then(|| "not answering: queued until it does".to_string()),
            blocked,
        }
    }));
    out
}

/// How setting the secret went on one machine, for the page's notice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    pub machine: String,
    pub result: Result<String, String>,
}

/// What a fleet-wide set did, kept in the session for the next page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FleetReport {
    pub secret: String,
    pub outcomes: Vec<Outcome>,
}

/// The words for a restart count after a set.
fn restarted(r: &crate::machine::api::SecretRestarts) -> String {
    let n = r.restarted.len();
    let mut out = match n {
        0 => "set".to_string(),
        1 => "set, restarted 1 unit".to_string(),
        n => format!("set, restarted {n} units"),
    };
    if !r.failed.is_empty() {
        out.push_str(&format!(" ({} failed to restart)", r.failed.len()));
    }
    out
}

fn message(e: AppError) -> String {
    match e {
        AppError::Quadlet(QuadletError::Validation(m)) => m,
        e => e.user_message(),
    }
}

/// Sets the secret on each picked machine (this hub through the local
/// path), queueing it for a machine that isn't answering. Each machine's
/// result is reported; one failing doesn't stop the rest.
pub async fn set_on(
    state: &AppState,
    targets: &[String],
    name: &str,
    value: &str,
    replace: bool,
    restart: bool,
) -> FleetReport {
    let sets = targets.iter().map(|key| async move {
        if key == LOCAL_PLACE {
            let result = async {
                crate::secrets::set(name, value.as_bytes(), replace).await?;
                tracing::info!(secret = name, replace, "podman secret set");
                if !restart {
                    return Ok(Default::default());
                }
                crate::machine::local::restart_secret_users(&state.quadlet_dir, &state.systemd, name)
                    .await
            }
            .await;
            return Outcome {
                machine: hub_name(),
                result: result.map(|r| restarted(&r)).map_err(message),
            };
        }
        let Some(linked) = state.fleet.get(key) else {
            return Outcome {
                machine: key.clone(),
                result: Err("isn't paired with this hub any more".into()),
            };
        };
        let machine = linked.entry.name.clone();
        let online = state.fleet.seen(key).is_some_and(|s| s.reach.is_online());
        let queue = || {
            state
                .fleet
                .queue_secret(key, name, value, restart)
                .map(|()| "queued until it answers".to_string())
                .map_err(message)
        };
        if linked.entry.permission == Permission::ReadOnly {
            return Outcome {
                machine,
                result: Err(format!("This hub has read-only access to {}.", linked.entry.name)),
            };
        }
        if !online {
            return Outcome {
                machine,
                result: queue(),
            };
        }
        if let Some(gap) = state.fleet.version_gap(key) {
            return Outcome {
                machine,
                result: Err(gap),
            };
        }
        let result = match linked.machine().set_secret(name, value, replace, restart).await {
            Ok(r) => {
                tracing::info!(machine = %linked.entry.name, secret = name, "secret set on another machine");
                Ok(restarted(&r))
            }
            // It stopped answering since the last check: queue it.
            Err(AppError::Remote(_)) => queue(),
            Err(e) => Err(message(e)),
        };
        Outcome { machine, result }
    });
    FleetReport {
        secret: name.to_string(),
        outcomes: join_all(sets).await,
    }
}

/// Which of the page's choice keys were ticked, hub first.
pub fn ticked(places_shown: bool, rest: &HashMap<String, String>) -> Vec<String> {
    crate::web::handlers::raw_create::chosen_places(places_shown, rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn unit(file: &str, raw: &str) -> QuadletUnit {
        crate::machine::UnitRecord {
            file_name: file.into(),
            group: String::new(),
            raw: raw.into(),
            status: None,
        }
        .into_unit(Path::new("/q"))
        .unwrap()
        .0
    }

    fn column(key: &str, stored: &[&str], units: Vec<QuadletUnit>) -> Column {
        Column {
            key: key.into(),
            name: key.into(),
            answer: Ok((stored.iter().map(|s| s.to_string()).collect(), units)),
        }
    }

    #[test]
    fn the_matrix_says_where_each_secret_is_set_missing_or_unknown() {
        let db = || {
            unit(
                "db.container",
                "[Container]\nImage=pg\nSecret=db-pass,type=env,target=P\n",
            )
        };
        let columns = vec![
            column("local", &["db-pass", "old-token"], vec![db()]),
            column("pi", &[], vec![db()]),
            column("vps", &[], vec![]),
            Column {
                key: "nas".into(),
                name: "nas".into(),
                answer: Err("timed out".into()),
            },
        ];
        let queued = vec![("nas".to_string(), "db-pass".to_string())];
        let rows = matrix(&columns, &queued);
        assert_eq!(
            rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["db-pass", "old-token"]
        );
        assert_eq!(
            rows[0].cells,
            vec![
                Cell::Set {
                    users: vec!["db.container".into()]
                },
                Cell::Missing {
                    users: vec!["db.container".into()]
                },
                Cell::Absent,
                Cell::Queued,
            ]
        );
        assert_eq!(
            rows[1].cells,
            vec![
                Cell::Set { users: vec![] },
                Cell::Absent,
                Cell::Absent,
                Cell::Unknown("timed out".into()),
            ]
        );
        assert_eq!(rows[0].suggested(&columns), vec!["pi"]);
        assert_eq!(rows[1].suggested(&columns), vec!["local"]);
    }

    #[test]
    fn a_secret_only_queued_still_gets_a_row() {
        let columns = vec![column("pi", &[], vec![])];
        let rows = matrix(&columns, &[("pi".into(), "new".into())]);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].cells, vec![Cell::Queued]);
    }

    #[test]
    fn a_restart_count_reads_as_words() {
        let mut r = crate::machine::api::SecretRestarts::default();
        assert_eq!(restarted(&r), "set");
        r.restarted = vec!["a".into(), "b".into()];
        r.failed = vec!["c".into()];
        assert_eq!(
            restarted(&r),
            "set, restarted 2 units (1 failed to restart)"
        );
    }
}
