//! `sooth-sync`: brings one folder of quadlets up to date from git, without
//! sooth. It runs in a small container that a timer starts; see
//! docs/v2-plan.md, section 5.2.
//!
//! [`Sync::run`] does one round. What it needs of the machine goes through
//! [`Machine`], so that tests can do without one.

mod git;
mod machine;
mod plan;
mod record;
mod settings;
mod staged;
mod sync;

#[cfg(test)]
mod testing;

pub use machine::{Machine, ThisMachine};
pub use record::{Failure, Record, Step};
pub use settings::{NotSet, Settings};
pub use sync::{Outcome, Sync};
