//! Reading and editing podman quadlet files. No I/O and no async: text in,
//! text and facts out.
//!
//! [`QuadletFile`] holds one file and keeps every byte it wasn't asked to
//! change. [`Unit`] is a file with its name and folder, which is what the
//! questions about references ([`refs`]), images ([`image`]) and ports
//! ([`ports`]) are asked of. [`dropins`] are read into it, and [`env`] files have
//! rules of their own.
//!
//! The reading rules are podman's own, checked against its generator in 5.4.2
//! and 6.2.1 (`tests/podman.rs`).

mod edits;
mod file;
mod name;
mod unit;

pub mod dropins;
pub mod env;
pub mod image;
pub mod ports;
pub mod refs;
pub mod version;

pub use edits::AutoUpdate;
pub use file::{EditError, Entry, Problem, ProblemKind, QuadletFile};
pub use name::{FileName, FolderPath, InvalidName, ServiceName};
pub use unit::{Unit, UnitKind};
