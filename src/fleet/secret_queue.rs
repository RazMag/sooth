//! Secrets waiting for a machine that wasn't answering when they were set
//! (the Secrets page's "queue it for offline machines"). Kept in
//! `secret-queue.json` beside the config file, owner-only like podman's own
//! file driver keeps secrets, so a queued value survives a hub restart.
//! [`super::Fleet::deliver_queued_secrets`] sends each one once its machine
//! answers again (the monitor calls it after every round) and forgets it.
//!
//! A later set of the same secret for the same machine replaces the queued
//! one; removing a machine drops what was queued for it.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::link::trust::now_secs;

const FILE: &str = "secret-queue.json";

/// One secret waiting for a machine. Its `Debug` hides the value.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queued {
    /// The machine's id.
    pub machine: String,
    pub name: String,
    pub value: String,
    /// Restart the units using it there once it's set.
    #[serde(default)]
    pub restart: bool,
    pub queued_at: u64,
}

impl std::fmt::Debug for Queued {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Queued")
            .field("machine", &self.machine)
            .field("name", &self.name)
            .field("value", &"<hidden>")
            .field("restart", &self.restart)
            .field("queued_at", &self.queued_at)
            .finish()
    }
}

#[derive(Default, Serialize, Deserialize)]
struct QueueFile {
    #[serde(default)]
    queued: Vec<Queued>,
}

pub struct SecretQueue {
    path: PathBuf,
    items: Mutex<Vec<Queued>>,
}

impl SecretQueue {
    /// The queue saved in `dir`; empty when there's none or it can't be read.
    pub fn load(dir: &Path) -> Self {
        let path = dir.join(FILE);
        let items = match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<QueueFile>(&text) {
                Ok(f) => f.queued,
                Err(e) => {
                    tracing::warn!(path = %path.display(), error = %e, "ignoring an unreadable secret queue");
                    Vec::new()
                }
            },
            Err(_) => Vec::new(),
        };
        Self {
            path,
            items: Mutex::new(items),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Queued>> {
        self.items.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, items: &[Queued]) -> Result<(), AppError> {
        if items.is_empty() {
            return match std::fs::remove_file(&self.path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(AppError::Internal(e.into())),
            };
        }
        let text = serde_json::to_string_pretty(&QueueFile {
            queued: items.to_vec(),
        })
        .map_err(|e| AppError::Internal(e.into()))?;
        crate::link::write_private(&self.path, &text)?;
        Ok(())
    }

    /// Queues `value` for the secret `name` on `machine`, in place of any
    /// value already waiting for it there.
    pub fn push(
        &self,
        machine: &str,
        name: &str,
        value: &str,
        restart: bool,
    ) -> Result<(), AppError> {
        let mut items = self.lock();
        let mut next = items.clone();
        next.retain(|q| !(q.machine == machine && q.name == name));
        next.push(Queued {
            machine: machine.to_string(),
            name: name.to_string(),
            value: value.to_string(),
            restart,
            queued_at: now_secs(),
        });
        self.save(&next)?;
        *items = next;
        Ok(())
    }

    /// What's waiting, as `(machine, name)`, without the values.
    pub fn pending(&self) -> Vec<(String, String)> {
        self.lock()
            .iter()
            .map(|q| (q.machine.clone(), q.name.clone()))
            .collect()
    }

    /// Everything waiting for `machine`, values included.
    pub fn for_machine(&self, machine: &str) -> Vec<Queued> {
        self.lock()
            .iter()
            .filter(|q| q.machine == machine)
            .cloned()
            .collect()
    }

    /// Forgets `item` if it's still the one queued (a newer value set
    /// meanwhile stays).
    pub fn done(&self, item: &Queued) -> Result<(), AppError> {
        self.retain(|q| q != item)
    }

    /// Forgets everything waiting for `machine`.
    pub fn forget_machine(&self, machine: &str) -> Result<(), AppError> {
        self.retain(|q| q.machine != machine)
    }

    fn retain(&self, keep: impl Fn(&Queued) -> bool) -> Result<(), AppError> {
        let mut items = self.lock();
        let next: Vec<Queued> = items.iter().filter(|q| keep(q)).cloned().collect();
        if next.len() != items.len() {
            self.save(&next)?;
            *items = next;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_queue_keeps_the_latest_value_per_machine_and_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let queue = SecretQueue::load(dir.path());
        queue.push("pi", "db-pass", "one", false).unwrap();
        queue.push("pi", "db-pass", "two", true).unwrap();
        queue.push("nas", "db-pass", "three", false).unwrap();
        assert_eq!(
            queue.pending(),
            vec![
                ("pi".to_string(), "db-pass".to_string()),
                ("nas".to_string(), "db-pass".to_string())
            ]
        );

        let again = SecretQueue::load(dir.path());
        let pi = again.for_machine("pi");
        assert_eq!(pi.len(), 1);
        assert_eq!(pi[0].value, "two");
        assert!(pi[0].restart);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join(FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        again.done(&pi[0]).unwrap();
        again.forget_machine("nas").unwrap();
        assert!(again.pending().is_empty());
        assert!(!dir.path().join(FILE).exists());
    }

    #[test]
    fn a_value_set_again_while_sending_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let queue = SecretQueue::load(dir.path());
        queue.push("pi", "db-pass", "old", false).unwrap();
        let sending = queue.for_machine("pi").remove(0);
        queue.push("pi", "db-pass", "new", false).unwrap();
        queue.done(&sending).unwrap();
        assert_eq!(queue.for_machine("pi")[0].value, "new");
    }

    #[test]
    fn a_queued_value_never_shows_in_debug_output() {
        let dir = tempfile::tempdir().unwrap();
        let queue = SecretQueue::load(dir.path());
        queue.push("pi", "db-pass", "hunter2", false).unwrap();
        assert!(!format!("{:?}", queue.for_machine("pi")).contains("hunter2"));
    }
}
