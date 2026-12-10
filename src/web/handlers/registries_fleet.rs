//! The Registries page across machines: each registry login's status on
//! every machine (saved, until reboot, or none), and logging in, out or
//! making a login permanent on the machines picked. Passwords never come
//! back from a machine, and one isn't queued for a machine that isn't
//! answering: a login is checked with the registry as it's made.

use futures_util::future::join_all;
use serde::{Deserialize, Serialize};

use crate::config::AppState;
use crate::error::AppError;
use crate::fleet::REACH_TIMEOUT;
use crate::link::trust::Permission;
use crate::quadlet::QuadletError;
use crate::registries::RegistryLogin;
use crate::web::handlers::secrets_fleet::Choice;
use crate::web::templates::generic::LOCAL_PLACE;
use crate::web::templates::overview::MachineInfo;

/// What one machine said: its registry logins, or why it couldn't be asked.
pub struct Column {
    pub key: String,
    pub name: String,
    pub answer: Result<Vec<RegistryLogin>, String>,
}

/// One registry on one machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cell {
    /// Logged in, as `user` when podman can name one.
    In {
        user: Option<String>,
        saved: bool,
        session: bool,
    },
    /// Not logged in there.
    Absent,
    /// It couldn't be asked; why.
    Unknown(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub registry: String,
    /// One per column, in column order.
    pub cells: Vec<Cell>,
}

impl Row {
    /// The username to prefill when the row's "Log in on…" is used: the
    /// first one any machine names.
    pub fn username(&self) -> Option<&str> {
        self.cells.iter().find_map(|c| match c {
            Cell::In { user: Some(u), .. } => Some(u.as_str()),
            _ => None,
        })
    }

    /// The machines without this login (or with only a session one), to
    /// tick when the row's "Log in on…" is used.
    pub fn suggested(&self, columns: &[Column]) -> Vec<String> {
        self.cells
            .iter()
            .zip(columns)
            .filter(|(c, _)| matches!(c, Cell::Absent | Cell::In { saved: false, .. }))
            .map(|(_, col)| col.key.clone())
            .collect()
    }
}

/// Every registry logged in to anywhere, with its cell on each machine.
pub fn matrix(columns: &[Column]) -> Vec<Row> {
    let mut registries: Vec<String> = columns
        .iter()
        .filter_map(|c| c.answer.as_ref().ok())
        .flatten()
        .map(|l| l.registry.clone())
        .collect();
    registries.sort();
    registries.dedup();
    registries
        .into_iter()
        .map(|registry| {
            let cells = columns
                .iter()
                .map(|col| match &col.answer {
                    Ok(logins) => match logins.iter().find(|l| l.registry == registry) {
                        Some(l) => Cell::In {
                            user: l.username.clone(),
                            saved: l.saved,
                            session: l.session,
                        },
                        None => Cell::Absent,
                    },
                    Err(why) => Cell::Unknown(why.clone()),
                })
                .collect();
            Row { registry, cells }
        })
        .collect()
}

pub fn hub_name() -> String {
    format!("{} (this hub)", MachineInfo::detect().hostname)
}

/// This hub's logins (already listed by the page) and every machine's,
/// asked all at once.
pub async fn columns(state: &AppState, hub: Result<Vec<RegistryLogin>, String>) -> Vec<Column> {
    let mut out = vec![Column {
        key: LOCAL_PLACE.to_string(),
        name: hub_name(),
        answer: hub,
    }];
    let asks = state.fleet.machines().into_iter().map(|linked| async move {
        let machine = linked.machine();
        let answer = match tokio::time::timeout(REACH_TIMEOUT, machine.registries()).await {
            Ok(Ok(logins)) => Ok(logins),
            Ok(Err(e)) => Err(message(e)),
            Err(_) => Err("didn't answer in time".to_string()),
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

/// Why the hub can't change registry logins on machine `id` right now.
fn blocked(state: &AppState, id: &str, permission: Permission) -> Option<String> {
    if permission == Permission::ReadOnly {
        Some("read-only access".to_string())
    } else if !state.fleet.seen(id).is_some_and(|s| s.reach.is_online()) {
        Some("not answering".to_string())
    } else {
        state
            .fleet
            .version_gap(id)
            .map(|_| "another sooth version".to_string())
    }
}

/// This hub and every machine, for the "Log in on" choices; none while the
/// hub has no machines. A machine that isn't answering can't be picked:
/// there's no queue for registry passwords.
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
    out.extend(machines.into_iter().map(|m| Choice {
        blocked: blocked(state, &m.entry.id, m.entry.permission),
        key: m.entry.id.clone(),
        name: m.entry.name.clone(),
        note: None,
    }));
    out
}

/// How one machine went, for the page's notice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    pub machine: String,
    pub result: Result<String, String>,
}

/// What an action across machines did, kept in the session for the next
/// page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub registry: String,
    pub outcomes: Vec<Outcome>,
}

impl Report {
    pub fn all_failed(&self) -> bool {
        self.outcomes.iter().all(|o| o.result.is_err())
    }
}

/// What to do on each picked machine.
pub enum Act<'a> {
    Login {
        username: &'a str,
        password: &'a str,
    },
    Logout,
    MakePermanent,
}

fn message(e: AppError) -> String {
    match e {
        AppError::Quadlet(QuadletError::Validation(m)) => m,
        AppError::Registry(e) if e.is_client_error() => e.to_string(),
        e => e.user_message(),
    }
}

/// The words for what an action did on one machine.
fn done(act: &Act, outcome: Option<crate::registries::LoginOutcome>) -> String {
    match act {
        Act::Login { .. } if outcome.is_some_and(|o| o.cleared_session) => {
            "logged in (the session-only login it replaces was removed)".to_string()
        }
        Act::Login { .. } => "logged in".to_string(),
        Act::Logout => "logged out".to_string(),
        Act::MakePermanent => "saved, so it outlasts a reboot".to_string(),
    }
}

/// Does `act` for `registry` on each picked machine (this hub through the
/// local path), all at once. One failing doesn't stop the rest.
pub async fn run_on(state: &AppState, targets: &[String], registry: &str, act: Act<'_>) -> Report {
    let act = &act;
    let runs = targets.iter().map(|key| async move {
        let (machine, run) = if key == LOCAL_PLACE {
            (hub_name(), state.machine.clone())
        } else {
            let Some(linked) = state.fleet.get(key) else {
                return Outcome {
                    machine: key.clone(),
                    result: Err("isn't paired with this hub any more".into()),
                };
            };
            if let Some(why) = blocked(state, key, linked.entry.permission) {
                return Outcome {
                    machine: linked.entry.name.clone(),
                    result: Err(why),
                };
            }
            (linked.entry.name.clone(), linked.machine())
        };
        let result = match act {
            Act::Login { username, password } => run
                .registry_login(registry, username, password)
                .await
                .map(Some),
            Act::Logout => run.registry_logout(registry).await.map(|()| None),
            Act::MakePermanent => run.registry_make_permanent(registry).await.map(|()| None),
        };
        // Registry and machine only -- never the password.
        match &result {
            Ok(_) => tracing::info!(registry, machine = %machine, "registry login changed"),
            Err(e) => {
                tracing::warn!(registry, machine = %machine, error = %e, "registry action failed")
            }
        }
        Outcome {
            machine,
            result: result.map(|o| done(act, o)).map_err(message),
        }
    });
    Report {
        registry: registry.to_string(),
        outcomes: join_all(runs).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login(registry: &str, saved: bool, session: bool) -> RegistryLogin {
        RegistryLogin {
            registry: registry.into(),
            username: Some("bot".into()),
            saved,
            session,
        }
    }

    fn column(key: &str, logins: Vec<RegistryLogin>) -> Column {
        Column {
            key: key.into(),
            name: key.into(),
            answer: Ok(logins),
        }
    }

    #[test]
    fn the_matrix_says_where_each_registry_is_logged_in() {
        let columns = vec![
            column(
                "local",
                vec![login("ghcr.io", true, false), login("quay.io", false, true)],
            ),
            column("pi", vec![login("quay.io", true, true)]),
            Column {
                key: "nas".into(),
                name: "nas".into(),
                answer: Err("timed out".into()),
            },
        ];
        let rows = matrix(&columns);
        assert_eq!(
            rows.iter().map(|r| r.registry.as_str()).collect::<Vec<_>>(),
            ["ghcr.io", "quay.io"]
        );
        let user = Some("bot".to_string());
        assert_eq!(
            rows[0].cells,
            vec![
                Cell::In {
                    user: user.clone(),
                    saved: true,
                    session: false
                },
                Cell::Absent,
                Cell::Unknown("timed out".into()),
            ]
        );
        let session = |c: &Cell| matches!(c, Cell::In { session: true, .. });
        assert!(session(&rows[1].cells[0]));
        assert!(session(&rows[1].cells[1]));
        assert!(!session(&rows[0].cells[0]));
        // Missing or session-only is where a saved login would help.
        assert_eq!(rows[0].suggested(&columns), vec!["pi"]);
        assert_eq!(rows[1].suggested(&columns), vec!["local"]);
        assert_eq!(rows[0].username(), Some("bot"));
    }

    #[test]
    fn a_report_reads_as_failed_only_when_every_machine_failed() {
        let ok = Outcome {
            machine: "a".into(),
            result: Ok("logged in".into()),
        };
        let bad = Outcome {
            machine: "b".into(),
            result: Err("nope".into()),
        };
        let report = |outcomes| Report {
            registry: "r".into(),
            outcomes,
        };
        assert!(report(vec![bad.clone()]).all_failed());
        assert!(!report(vec![ok, bad]).all_failed());
    }
}
