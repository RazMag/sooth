//! One machine, local or over SSH.
//!
//! [`Transport`] is the only part that knows which of the two it is. Files,
//! systemd, podman and the journal are written once on top of it.
//!
//! What runs on a machine is always a shell script sent to `sh -s` over its
//! standard input, here as well as over SSH. See [`Cmd`] for why.
//!
//! A program in a container has no way to run something on its machine, except
//! through systemd: see [`Transport::outside`].
//!
//! [`Machine`] puts it together: it keeps a [`model::Snapshot`] of a machine up
//! to date for as long as it exists.

mod command;
mod environment;
mod error;
mod host_key;
mod machine;
mod outside;
mod ssh;
mod transport;
mod watch;

pub mod activity;
pub mod alerts;
pub mod backups;
pub mod check;
pub mod env;
pub mod facts;
pub mod files;
pub mod journal;
pub mod model;
pub mod podman;
pub mod supplies;
pub mod syncs;
pub mod systemd;
pub mod timers;
pub mod updates;

pub use command::{Cmd, Output};
pub use error::{Error, Result, SshProblem};
pub use host_key::HostKey;
pub use machine::{ChangeError, Follower, Found, Machine};
pub use ssh::SshHost;
pub use transport::{Bus, Lines, Transport};
