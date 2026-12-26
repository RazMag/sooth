//! The HTTP API, login, config and the embedded interface, and in time self-update.
//!
//! Everything a page shows comes from the machines' live models: a request
//! reads those and never waits for a machine. A library as well as the
//! program, so that tests can call the [`router`].

mod api;
mod auth;
mod config;
mod error;
mod events;
mod machines;
mod run;
mod types;
mod units;
mod web;

pub use api::{App, router};
pub use auth::hash_password;
pub use config::{Config, MachineConfig, MachineId};
pub use machines::Machines;
pub use run::run;
