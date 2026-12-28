//! The HTTP API, login, config and the embedded interface, and in time self-update.
//!
//! Everything a page shows comes from the machines' live models: a request
//! reads those and never waits for a machine. A library as well as the
//! program, so that tests can call the [`router`].

mod alerts;
mod api;
mod auth;
mod backups;
mod beside;
mod commits;
mod config;
mod config_file;
mod error;
mod events;
mod folders;
mod images;
mod machines;
mod repos;
mod run;
mod ssh;
mod supplies;
mod switch;
mod syncs;
#[cfg(test)]
mod testing;
mod timers;
mod types;
mod units;
mod updates;
mod web;

pub use api::{App, router};
pub use auth::hash_password;
pub use config::{Config, MachineConfig, MachineId};
pub use machines::Machines;
pub use run::run;
