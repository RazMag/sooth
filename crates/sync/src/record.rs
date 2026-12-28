//! What has to be remembered from one run to the next.
//!
//! Sooth reads the record of failures and the state, so a new field has to be optional.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::plan::Plan;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    /// Something on the machine is in the way: edits, or another folder.
    Prepare,
    Fetch,
    Check,
    Pull,
    Stop,
    Update,
    Load,
    Start,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    pub step: Step,
    /// `None` if it's about no commit in particular.
    pub commit: Option<String>,
    pub reason: String,
    /// When it was first seen, in seconds since 1970.
    pub since: u64,
    /// The files of the repository that were changed on the machine, if that is why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edited: Vec<String>,
}

impl Failure {
    pub(crate) fn new(step: Step, commit: Option<&str>, reason: impl fmt::Display) -> Self {
        Self {
            step,
            commit: commit.map(str::to_string),
            reason: reason.to_string(),
            since: now(),
            edited: Vec::new(),
        }
    }

    /// There are edits that the repository doesn't have.
    pub(crate) fn edited(files: Vec<String>) -> Self {
        let names = files.join(", ");
        let reason = format!("these files were changed on this machine: {names}");
        Self {
            edited: files,
            ..Self::new(Step::Prepare, None, reason)
        }
    }

    /// Whether the same commit isn't tried again: podman doesn't take it, or
    /// services were stopped for it already.
    pub fn is_final(&self) -> bool {
        !matches!(self.step, Step::Prepare | Step::Fetch | Step::Pull)
    }

    fn is_same(&self, other: &Self) -> bool {
        // Different things can be in the way. The words of the others can differ
        // for one and the same reason.
        let same_reason = self.step != Step::Prepare || self.reason == other.reason;
        self.step == other.step && self.commit == other.commit && same_reason
    }
}

/// In seconds since 1970.
pub(crate) fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| now.as_secs())
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let doing = match self.step {
            Step::Prepare => "can't begin",
            Step::Fetch => "can't fetch",
            Step::Check => "the new files can't be used",
            Step::Pull => "can't download an image",
            Step::Stop => "can't stop what was removed",
            Step::Update => "can't change the files",
            Step::Load => "systemd didn't load the new files, so the old ones are back",
            Step::Start => "the files are up to date, but not everything started",
        };
        if let Some(commit) = &self.commit {
            write!(f, "{}: ", short(commit))?;
        }
        write!(f, "{doing}: {}", self.reason)
    }
}

pub(crate) fn short(commit: &str) -> &str {
    commit.get(..10).unwrap_or(commit)
}

/// The failures that nothing has solved yet. Two, because the network can fail
/// while a commit is already known to be bad, and that must not be forgotten.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    /// About a commit that isn't tried again.
    pub commit: Option<Failure>,
    /// What every run tries again.
    pub waiting: Option<Failure>,
}

impl Record {
    /// Adds a failure. False if it's the one that was there.
    pub(crate) fn add(&mut self, mut failure: Failure) -> bool {
        let place = match failure.is_final() {
            true => {
                self.waiting = None;
                &mut self.commit
            }
            false => &mut self.waiting,
        };
        let known = place.as_ref().filter(|old| old.is_same(&failure));
        let is_new = known.is_none();
        if let Some(old) = known {
            failure.since = old.since;
        }
        *place = Some(failure);
        is_new
    }
}

/// Where the folder is. Only for people: no run goes by it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// The commit whose files are in place.
    pub commit: Option<Commit>,
    /// Since when, in seconds since 1970, as is `asked`.
    pub since: u64,
    /// When the server has last said what it has.
    pub asked: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commit {
    pub id: String,
    /// The first line of its message.
    pub subject: String,
    /// When it was made.
    pub time: u64,
}

impl State {
    pub(crate) fn update(&mut self, commit: Option<Commit>, asked: bool) {
        if self.commit.as_ref().map(|c| &c.id) != commit.as_ref().map(|c| &c.id) {
            self.since = now();
        }
        self.commit = commit;
        if asked {
            self.asked = now();
        }
    }
}

pub(crate) const FAILURES: &str = "failures.json";
pub(crate) const STATE: &str = "state.json";
/// Sooth writes this one: the edited files that the next run may put back.
pub(crate) const DISCARD: &str = "discard.json";

/// The files next to the checkout.
#[derive(Debug, Clone)]
pub(crate) struct Notes {
    folder: PathBuf,
}

impl Notes {
    pub(crate) fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    /// Without the file, or if nobody can read it, there is nothing to remember.
    pub(crate) fn record(&self) -> Record {
        self.read(FAILURES).unwrap_or_default()
    }

    pub(crate) fn set_record(&self, record: &Record) -> io::Result<()> {
        let some = (*record != Record::default()).then_some(record);
        self.write(FAILURES, some)
    }

    pub(crate) fn state(&self) -> State {
        self.read(STATE).unwrap_or_default()
    }

    pub(crate) fn set_state(&self, state: &State) -> io::Result<()> {
        self.write(STATE, Some(state))
    }

    /// Only once: whoever wants it again has to ask again.
    pub(crate) fn take_discarded(&self) -> Vec<String> {
        let files = self.read(DISCARD).unwrap_or_default();
        match self.write(DISCARD, None::<&()>) {
            Ok(()) => files,
            Err(_) => Vec::new(),
        }
    }

    /// What a run has begun to change and may not have finished.
    pub(crate) fn unfinished(&self) -> Option<Plan> {
        self.read("unfinished.json")
    }

    pub(crate) fn set_unfinished(&self, plan: Option<&Plan>) -> io::Result<()> {
        self.write("unfinished.json", plan)
    }

    fn read<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        serde_json::from_slice(&fs::read(self.folder.join(name)).ok()?).ok()
    }

    fn write(&self, name: &str, what: Option<&impl Serialize>) -> io::Result<()> {
        let path = self.folder.join(name);
        let Some(what) = what else {
            return match fs::remove_file(&path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        };
        fs::create_dir_all(&self.folder)?;
        write_whole(&path, &serde_json::to_vec_pretty(what)?)
    }
}

/// So that nobody ever finds half a file.
fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let new = path.with_extension("new");
    fs::write(&new, bytes)?;
    fs::File::open(&new)?.sync_all()?;
    fs::rename(&new, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repeat_is_not_new() {
        let mut record = Record::default();
        let offline = |reason: &str| Failure::new(Step::Fetch, None, reason);
        let bad = |commit: &str| Failure::new(Step::Check, Some(commit), "no");
        assert!(record.add(offline("no route")));
        assert!(!record.add(offline("no answer")));
        assert_eq!(record.waiting.as_ref().unwrap().reason, "no answer");
        // To find out about a commit, it had to be fetched.
        assert!(record.add(bad("a")));
        assert_eq!(record.waiting, None);
        assert!(record.add(offline("no route")));
        assert!(!record.add(bad("a")));
        assert!(record.add(bad("b")));
    }

    #[test]
    fn notes_come_back() {
        let folder = tempfile::tempdir().unwrap();
        let notes = Notes::new(folder.path().join("media"));
        assert_eq!(notes.record(), Record::default());
        let mut record = Record::default();
        record.add(Failure::new(Step::Pull, Some("a"), "no"));
        notes.set_record(&record).unwrap();
        assert_eq!(notes.record(), record);
        notes.set_record(&Record::default()).unwrap();
        assert!(!folder.path().join("media/failures.json").exists());
        notes.set_record(&Record::default()).unwrap();
        fs::write(folder.path().join("media/failures.json"), "{").unwrap();
        assert_eq!(notes.record(), Record::default());
    }
}
