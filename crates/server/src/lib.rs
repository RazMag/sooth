//! The HTTP API, login, config and the embedded interface.
//!
//! Everything a page shows comes from the machines' live models: a request
//! reads those and never waits for a machine. A library as well as the
//! program, so that tests can call the [`router`].

mod activity;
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
mod looks;
mod machines;
mod renew;
mod repos;
mod run;
mod settings;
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
mod v1;
mod web;

pub use api::{App, router};
pub use auth::hash_password;
pub use config::{Config, MachineConfig, MachineId};
pub use machines::Machines;
pub use run::run;
