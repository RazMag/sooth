//! The Environment page across machines: each `${NAME}` as the same on
//! every machine, N different values, or missing where a unit needs it, and
//! setting or removing one on the machines picked. A machine reports only
//! the names configured or used there (`hostenv::HostVar`), never the rest
//! of its environment.

use std::collections::BTreeSet;

use futures_util::future::join_all;
use serde::{Deserialize, Serialize};

use crate::config::AppState;
use crate::error::AppError;
use crate::fleet::REACH_TIMEOUT;
use crate::hostenv::HostVar;
use crate::quadlet::QuadletError;
use crate::web::handlers::fleet_pick::{Outcome, blocked, hub_name};
use crate::web::templates::generic::LOCAL_PLACE;

/// What one machine said: its variables, or why it couldn't be asked.
pub struct Column {
    pub key: String,
    pub name: String,
    pub answer: Result<Vec<HostVar>, String>,
}

/// One variable on one machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cell {
    /// Set there. `pending` when the running manager doesn't have this
    /// value yet (it applies at the next login); `managed` when sooth set
    /// it, so it can be removed from here.
    Value {
        value: String,
        pending: bool,
        managed: bool,
        users: Vec<String>,
    },
    /// Not set, but these units there use it.
    Missing { users: Vec<String> },
    /// Not set and not used there.
    Absent,
    /// It couldn't be asked; why.
    Unknown(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    /// One per column, in column order.
    pub cells: Vec<Cell>,
}

/// How a variable compares across the machines that have it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Agreement {
    /// One value wherever it's set (or set on one machine only).
    Same,
    /// This many distinct values.
    Different(usize),
    /// Set nowhere that answered.
    Unset,
}

impl Row {
    fn values(&self) -> impl Iterator<Item = &str> {
        self.cells.iter().filter_map(|c| match c {
            Cell::Value { value, .. } => Some(value.as_str()),
            _ => None,
        })
    }

    pub fn agreement(&self) -> Agreement {
        let distinct: BTreeSet<&str> = self.values().collect();
        match distinct.len() {
            0 => Agreement::Unset,
            1 => Agreement::Same,
            n => Agreement::Different(n),
        }
    }

    /// The machines where a unit needs it and it isn't set.
    pub fn missing_on<'a>(&self, columns: &'a [Column]) -> Vec<&'a str> {
        self.cells
            .iter()
            .zip(columns)
            .filter(|(c, _)| matches!(c, Cell::Missing { .. }))
            .map(|(_, col)| col.name.as_str())
            .collect()
    }

    /// The value to prefill when the row's "Set on…" is used: the one most
    /// machines have (the first such, on a tie).
    pub fn common_value(&self) -> Option<&str> {
        let mut best: Option<(&str, usize)> = None;
        for v in self.values() {
            let n = self.values().filter(|w| *w == v).count();
            if best.is_none_or(|(_, m)| n > m) {
                best = Some((v, n));
            }
        }
        best.map(|(v, _)| v)
    }

    /// The machines to tick for "Set on…": those missing it, else those
    /// whose value differs from the common one, else all that have it.
    pub fn suggested(&self, columns: &[Column]) -> Vec<String> {
        let pick = |want: &dyn Fn(&Cell) -> bool| -> Vec<String> {
            self.cells
                .iter()
                .zip(columns)
                .filter(|(c, _)| want(c))
                .map(|(_, col)| col.key.clone())
                .collect()
        };
        let missing = pick(&|c| matches!(c, Cell::Missing { .. }));
        if !missing.is_empty() {
            return missing;
        }
        let common = self.common_value();
        let odd =
            pick(&|c| matches!(c, Cell::Value { value, .. } if Some(value.as_str()) != common));
        if !odd.is_empty() {
            return odd;
        }
        pick(&|c| matches!(c, Cell::Value { .. }))
    }
}

/// Every variable configured or used anywhere, with its cell on each
/// machine.
pub fn matrix(columns: &[Column]) -> Vec<Row> {
    let names: BTreeSet<String> = columns
        .iter()
        .filter_map(|c| c.answer.as_ref().ok())
        .flatten()
        .map(|v| v.name.clone())
        .collect();
    names
        .into_iter()
        .map(|name| {
            let cells = columns
                .iter()
                .map(|col| match &col.answer {
                    Ok(vars) => match vars.iter().find(|v| v.name == name) {
                        Some(v) => match v.effective() {
                            Some(value) => Cell::Value {
                                value: value.to_string(),
                                pending: v.live.as_deref() != v.file.as_deref() && v.file.is_some(),
                                managed: v.managed,
                                users: v.used_by.clone(),
                            },
                            None if v.used_by.is_empty() => Cell::Absent,
                            None => Cell::Missing {
                                users: v.used_by.clone(),
                            },
                        },
                        None => Cell::Absent,
                    },
                    Err(why) => Cell::Unknown(why.clone()),
                })
                .collect();
            Row { name, cells }
        })
        .collect()
}

/// This hub's variables and every machine's, asked all at once.
pub async fn columns(state: &AppState) -> Vec<Column> {
    let ask = |machine: crate::machine::Machine| async move {
        match tokio::time::timeout(REACH_TIMEOUT, machine.host_vars()).await {
            Ok(Ok(vars)) => Ok(vars),
            Ok(Err(e)) => Err(message(e)),
            Err(_) => Err("didn't answer in time".to_string()),
        }
    };
    let hub = async {
        Column {
            key: LOCAL_PLACE.to_string(),
            name: hub_name(),
            answer: ask(state.machine.clone()).await,
        }
    };
    let others = join_all(state.fleet.machines().into_iter().map(|linked| async move {
        Column {
            key: linked.entry.id.clone(),
            name: linked.entry.name.clone(),
            answer: ask(linked.machine()).await,
        }
    }));
    let (hub, others) = tokio::join!(hub, others);
    let mut out = vec![hub];
    out.extend(others);
    out
}

/// What a change across machines did, kept in the session for the next
/// page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub name: String,
    pub outcomes: Vec<Outcome>,
}

impl Report {
    pub fn all_failed(&self) -> bool {
        self.outcomes.iter().all(|o| o.result.is_err())
    }
}

/// What to do on each picked machine.
pub enum Act<'a> {
    Set(&'a str),
    Unset,
}

fn message(e: AppError) -> String {
    match e {
        AppError::Quadlet(QuadletError::Validation(m)) => m,
        e => e.user_message(),
    }
}

fn done(act: &Act, live: bool) -> String {
    match (act, live) {
        (Act::Set(_), true) => "set".to_string(),
        (Act::Set(_), false) => "set (applies at the next login there)".to_string(),
        (Act::Unset, true) => "removed".to_string(),
        (Act::Unset, false) => {
            "removed (the running manager keeps it until the next login)".to_string()
        }
    }
}

/// Does `act` for `name` on each picked machine (this hub through the local
/// path), all at once. One failing doesn't stop the rest.
pub async fn run_on(state: &AppState, targets: &[String], name: &str, act: Act<'_>) -> Report {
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
            Act::Set(value) => run.set_host_var(name, value).await,
            Act::Unset => run.unset_host_var(name).await,
        };
        if let Err(e) = &result {
            tracing::warn!(var = name, machine = %machine, error = %e, "host variable change failed");
        }
        Outcome {
            machine,
            result: result.map(|live| done(act, live)).map_err(message),
        }
    });
    Report {
        name: name.to_string(),
        outcomes: join_all(runs).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn var(name: &str, value: Option<&str>, used_by: &[&str]) -> HostVar {
        HostVar {
            name: name.into(),
            file: value.map(str::to_string),
            managed: true,
            live: value.map(str::to_string),
            used_by: used_by.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn column(key: &str, vars: Vec<HostVar>) -> Column {
        Column {
            key: key.into(),
            name: key.into(),
            answer: Ok(vars),
        }
    }

    #[test]
    fn the_matrix_says_same_different_or_missing() {
        let columns = vec![
            column(
                "local",
                vec![var("TAG", Some("1.2"), &[]), var("DATA", Some("/a"), &[])],
            ),
            column(
                "pi",
                vec![
                    var("TAG", Some("1.2"), &["web.container"]),
                    var("DATA", Some("/b"), &[]),
                ],
            ),
            column("vps", vec![var("TAG", None, &["web.container"])]),
            Column {
                key: "nas".into(),
                name: "nas".into(),
                answer: Err("timed out".into()),
            },
        ];
        let rows = matrix(&columns);
        assert_eq!(
            rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["DATA", "TAG"]
        );
        let (data, tag) = (&rows[0], &rows[1]);
        assert_eq!(data.agreement(), Agreement::Different(2));
        assert_eq!(tag.agreement(), Agreement::Same);
        assert_eq!(tag.missing_on(&columns), ["vps"]);
        assert_eq!(
            tag.cells[2],
            Cell::Missing {
                users: vec!["web.container".into()]
            }
        );
        assert_eq!(data.cells[2], Cell::Absent);
        assert_eq!(data.cells[3], Cell::Unknown("timed out".into()));
        // Missing comes first; otherwise the odd ones out.
        assert_eq!(tag.suggested(&columns), ["vps"]);
        assert_eq!(tag.common_value(), Some("1.2"));
        assert_eq!(data.common_value(), Some("/a"));
        assert_eq!(data.suggested(&columns), ["pi"]);
    }

    #[test]
    fn a_value_the_manager_lacks_reads_as_pending() {
        let mut v = var("TAG", Some("1.3"), &[]);
        v.live = Some("1.2".into());
        let rows = matrix(&[column("local", vec![v.clone()])]);
        assert!(
            matches!(&rows[0].cells[0], Cell::Value { value, pending: true, .. } if value == "1.2")
        );
        v.live = None;
        let rows = matrix(&[column("local", vec![v])]);
        assert!(
            matches!(&rows[0].cells[0], Cell::Value { value, pending: true, .. } if value == "1.3")
        );
    }
}
