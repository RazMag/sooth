//! All machines, by name.

use std::collections::BTreeMap;

use futures_util::future::join_all;
use host::{Follower, Machine};

use crate::{Config, MachineId};

#[derive(Debug)]
pub struct Machines(BTreeMap<MachineId, Machine>);

impl Machines {
    /// Begins to connect to all of them at once. Has to be called inside a
    /// tokio runtime.
    pub fn start(config: &Config) -> anyhow::Result<Self> {
        let machines = config.machines()?.into_iter();
        Ok(Self(
            machines
                .map(|(id, files)| (id, Machine::start(files)))
                .collect(),
        ))
    }

    pub(crate) fn get(&self, id: &str) -> Option<&Machine> {
        self.0.get(id)
    }

    pub(crate) fn follow(&self) -> Vec<(MachineId, Follower)> {
        let follow = |(id, machine): (&MachineId, &Machine)| (id.clone(), machine.follow());
        self.0.iter().map(follow).collect()
    }

    pub async fn stop(self) {
        join_all(self.0.into_values().map(Machine::stop)).await;
    }
}
