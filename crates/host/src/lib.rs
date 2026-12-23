//! One machine, local or over SSH.
//!
//! [`Transport`] is the only part that knows which of the two it is. Files,
//! systemd, podman and the journal are written once on top of it.
//!
//! What runs on a machine is always a shell script sent to `sh -s` over its
//! standard input, here as well as over SSH. See [`Cmd`] for why.

mod command;
mod error;
mod ssh;
mod transport;

pub mod check;
pub mod facts;
pub mod files;
pub mod journal;
pub mod podman;
pub mod systemd;

pub use command::{Cmd, Output};
pub use error::{Error, Result, SshProblem};
pub use ssh::SshHost;
pub use transport::{Bus, Lines, Transport};
