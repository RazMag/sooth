//! The hub's live line to each machine: one task per paired machine follows
//! its agent's event stream (`GET /api/v1/events`, see
//! [`RemoteMachine::watch`](crate::machine::remote::RemoteMachine::watch))
//! and re-broadcasts each change on this hub's own event channel as
//! [`DashboardEvent::Machine`], so pages showing that machine redraw within
//! a second instead of waiting for a timer.
//!
//! [`spawn`] keeps the set of streams matching the fleet: a machine added
//! gets one, a machine removed loses its own, and a machine whose entry
//! changed (a new address, key or hub key) gets a fresh one on the new
//! client. A stream that drops is reopened with backoff; when it reopens,
//! [`MachineChange::Connected`] tells listeners that whatever happened in
//! between was missed.

use std::collections::HashMap;
use std::time::Duration;

use tokio::task::JoinHandle;

use super::{Fleet, Linked, MachineEntry};
use crate::events::{DashboardEvent, MachineChange};
use crate::machine::remote::Watched;

/// How often the set of streams is matched against the fleet.
pub const RECONCILE: Duration = Duration::from_secs(3);
/// The first wait before reopening a dropped stream, doubled up to
/// [`MAX_BACKOFF`] while it keeps failing.
const MIN_BACKOFF: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(30);

/// A machine's stream task, aborted when dropped -- so aborting [`spawn`]'s
/// task ends every stream with it.
struct Following {
    entry: MachineEntry,
    task: JoinHandle<()>,
}

impl Drop for Following {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Starts following every machine, now and as the fleet changes.
pub fn spawn(fleet: Fleet) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut following: HashMap<String, Following> = HashMap::new();
        loop {
            let machines = fleet.machines();
            following.retain(|id, f| {
                machines
                    .iter()
                    .any(|m| &m.entry.id == id && m.entry == f.entry)
            });
            for linked in machines {
                following
                    .entry(linked.entry.id.clone())
                    .or_insert_with(|| Following {
                        entry: linked.entry.clone(),
                        task: tokio::spawn(follow(fleet.clone(), linked)),
                    });
            }
            tokio::time::sleep(RECONCILE).await;
        }
    })
}

/// Follows one machine's stream for as long as the task lives.
async fn follow(fleet: Fleet, linked: Linked) {
    let id = linked.entry.id.clone();
    let mut backoff = MIN_BACKOFF;
    loop {
        let mut opened = false;
        let result = linked
            .remote
            .watch(|watched| {
                let change = match watched {
                    Watched::Open => {
                        opened = true;
                        MachineChange::Connected
                    }
                    Watched::Change(change) => change,
                };
                fleet.send(DashboardEvent::Machine {
                    id: id.clone(),
                    change,
                });
            })
            .await;
        if opened {
            backoff = MIN_BACKOFF;
            // It was up a moment ago; find out now whether it still is, so
            // its dot doesn't wait for the next round of checks.
            fleet.check(&linked).await;
        }
        if let Err(e) = result {
            tracing::debug!(machine = %linked.entry.name, error = %e, "machine event stream closed");
        }
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(MAX_BACKOFF);
    }
}
