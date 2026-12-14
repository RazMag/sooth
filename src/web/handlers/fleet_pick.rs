//! Picking machines for a change that can't wait for one to answer (a
//! registry login, a host variable): the choices to tick, why one can't be
//! ticked, and how each went.

use serde::{Deserialize, Serialize};

use crate::config::AppState;
use crate::link::trust::Permission;
use crate::web::handlers::secrets_fleet::Choice;
use crate::web::templates::generic::LOCAL_PLACE;
use crate::web::templates::overview::MachineInfo;

pub fn hub_name() -> String {
    format!("{} (this hub)", MachineInfo::detect().hostname)
}

/// Why the hub can't change machine `id` right now.
pub fn blocked(state: &AppState, id: &str, permission: Permission) -> Option<String> {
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

/// This hub and every machine; none while the hub has no machines. A
/// machine that isn't answering can't be picked: nothing is queued.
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
