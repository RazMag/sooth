//! Keeping a [`Snapshot`] of a machine up to date.
//!
//! One task per machine reads everything when it connects, and from then on
//! follows what systemd reports and what happens to the files. Nothing else
//! writes to the snapshot. When the connection is lost the task keeps trying,
//! and then reads everything again, because what happened meanwhile was never
//! reported.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::{Arc, Weak};
use std::time::{Duration, SystemTime};

use quadlet::ServiceName;
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::facts::Facts;
use crate::files::{FilePath, Files, Revision, Stamp, Tree, WriteError};
use crate::model::{LinkState, Snapshot, Update};
use crate::systemd::{Change, Changes, Systemd, UnitState};
use crate::watch::FolderWatch;
use crate::{Error, Result, SshProblem, Transport};

/// How often to look for changed files, while someone follows the machine and
/// while nobody does.
const LOOK_FOLLOWED: Duration = Duration::from_secs(10);
const LOOK_ALONE: Duration = Duration::from_secs(5 * 60);

/// The first and the longest wait before connecting again. It never gives up:
/// a reboot can take minutes.
const RETRY: (Duration, Duration) = (Duration::from_secs(2), Duration::from_secs(15));
/// The same after a refused login. Slow enough for a server that locks out
/// whoever fails to log in five times in ten minutes. It's tried at all because
/// a machine that is starting refuses logins too.
const RETRY_REFUSED: (Duration, Duration) = (Duration::from_secs(60), Duration::from_secs(300));

/// How long to wait for the reason when a connection breaks.
const LAST_WORDS: Duration = Duration::from_secs(5);

/// How long a change of our own may take to get into the snapshot.
const SHOWN: Duration = Duration::from_secs(5);

#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    /// The file is as it was.
    #[error(transparent)]
    Write(#[from] WriteError),
    /// The file is written, but systemd goes on with the old one.
    #[error(transparent)]
    NotReloaded(Error),
}

/// A machine, and all that is known about it. Followed until this is dropped.
#[derive(Debug)]
pub struct Machine {
    files: Files,
    shared: Arc<Shared>,
    systemd: watch::Receiver<Weak<Systemd>>,
    task: JoinHandle<()>,
}

impl Machine {
    /// Returns at once. The snapshot says how far it got. Has to be called
    /// inside a tokio runtime.
    pub fn start(files: Files) -> Self {
        let shared = Arc::new(Shared::new());
        let (current, systemd) = watch::channel(Weak::new());
        let connect = Real {
            files: files.clone(),
            current,
        };
        Self {
            files,
            task: tokio::spawn(run(connect, shared.clone())),
            shared,
            systemd,
        }
    }

    /// What is known now. Never waits for the machine.
    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.shared.snapshot.borrow().clone()
    }

    /// The snapshot and everything that changes afterwards. As long as someone
    /// follows a machine, changed files are looked for more often.
    pub fn follow(&self) -> Follower {
        self.shared.follow()
    }

    /// Tries to connect now, say because the user has just accepted the
    /// machine's key, and waits until that has worked or failed. The snapshot
    /// says which.
    pub async fn retry(&self) {
        self.shared.retry().await;
    }

    /// To do something with the machine's units. [`Error::Offline`] if there
    /// is no connection: nothing is kept for later.
    pub fn systemd(&self) -> Result<Arc<Systemd>> {
        self.online()?;
        self.systemd.borrow().upgrade().ok_or(Error::Offline)
    }

    /// To change files. [`Error::Offline`] if there is no connection.
    pub fn files(&self) -> Result<&Files> {
        self.online()?;
        Ok(&self.files)
    }

    /// Writes a file, as [`Files::write`] does, and has systemd read its units
    /// again. Comes back once the snapshot has the new text, if it's a quadlet.
    pub async fn save(
        &self,
        path: &FilePath,
        text: &str,
        based_on: Option<&Revision>,
    ) -> Result<(), SaveError> {
        let systemd = self.systemd().map_err(WriteError::from)?;
        let mut follower = self.follow();
        self.files.write(path, text, based_on).await?;
        systemd.reload().await.map_err(SaveError::NotReloaded)?;
        let is_there = |snapshot: &Snapshot| {
            let mut units = snapshot.units.values();
            units.any(|u| FilePath::of(&u.unit) == *path && u.unit.file.to_string() == text)
        };
        // Someone else may have changed it once more, so it can't be for ever.
        let shown =
            async { while !is_there(follower.snapshot()) && follower.next().await.is_some() {} };
        let _ = tokio::time::timeout(SHOWN, shown).await;
        Ok(())
    }

    /// To run something else. [`Error::Offline`] if there is no connection.
    pub fn transport(&self) -> Result<&Transport> {
        self.online()?;
        Ok(self.files.transport())
    }

    fn online(&self) -> Result<()> {
        let online = self.shared.snapshot.borrow().link.is_online();
        online.then_some(()).ok_or(Error::Offline)
    }

    /// Ends everything, including the connection.
    pub async fn stop(mut self) {
        self.task.abort();
        let _ = (&mut self.task).await;
        self.files.transport().close().await;
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// See [`Machine::follow`].
#[derive(Debug)]
pub struct Follower {
    receiver: watch::Receiver<Arc<Snapshot>>,
    seen: Arc<Snapshot>,
}

impl Follower {
    /// What the next update is added to.
    pub fn snapshot(&self) -> &Arc<Snapshot> {
        &self.seen
    }

    /// Everything that has changed since the last call, as one update however
    /// long ago that was. So a slow follower misses nothing. `None` when the
    /// machine is no longer followed. Safe to use in `select!`.
    pub async fn next(&mut self) -> Option<Update> {
        loop {
            self.receiver.changed().await.ok()?;
            let now = self.receiver.borrow_and_update().clone();
            let update = now.changes_since(&self.seen);
            // Something can have changed back before we looked.
            if !update.is_empty() {
                self.seen = now;
                return Some(update);
            }
        }
    }
}

/// What the task and the [`Machine`] share.
#[derive(Debug)]
struct Shared {
    snapshot: watch::Sender<Arc<Snapshot>>,
    /// Someone has begun to follow.
    followed: Notify,
    retry: Notify,
    /// Goes up when an attempt to connect has worked or failed.
    attempts: watch::Sender<u64>,
}

impl Shared {
    fn new() -> Self {
        Self {
            snapshot: watch::Sender::new(Arc::new(Snapshot::new())),
            followed: Notify::new(),
            retry: Notify::new(),
            attempts: watch::Sender::new(0),
        }
    }

    async fn retry(&self) {
        let mut attempts = self.attempts.subscribe();
        if self.snapshot.borrow().link.is_online() {
            return;
        }
        self.retry.notify_one();
        // Fails only if there is nobody left to try.
        let _ = attempts.changed().await;
    }

    fn attempted(&self) {
        self.attempts.send_modify(|n| *n += 1);
    }

    fn follow(&self) -> Follower {
        let mut receiver = self.snapshot.subscribe();
        let seen = receiver.borrow_and_update().clone();
        self.followed.notify_one();
        Follower { receiver, seen }
    }

    /// Changes the snapshot. It gets a new number only if it's then different.
    fn edit(&self, edit: impl FnOnce(&mut Snapshot)) {
        self.snapshot.send_if_modified(|current| {
            let mut next = Snapshot::clone(current);
            edit(&mut next);
            if next.changes_since(current).is_empty() {
                return false;
            }
            next.rev += 1;
            *current = Arc::new(next);
            true
        });
    }
}

/// How to reach a machine. A trait so that the task can be tested without one.
trait Connect: Send + Sync + 'static {
    type Session: Session;

    /// Connects and reads what there is. Changes from before the reading on
    /// are reported by the session.
    fn connect(&self) -> impl Future<Output = Result<(Self::Session, Facts, Tree)>> + Send;
}

trait Session: Send + Sync {
    /// The next thing to happen, or why the connection was lost. Has to be
    /// safe to use in `select!`.
    fn next(&mut self) -> impl Future<Output = Result<Event>> + Send;
    /// The same, if it has already happened.
    fn next_ready(&mut self) -> Option<Event>;
    fn stamp(&self) -> impl Future<Output = Result<Stamp>> + Send;
    fn read_tree(&mut self) -> impl Future<Output = Result<Tree>> + Send;
    fn states(
        &self,
        services: &[ServiceName],
    ) -> impl Future<Output = Result<BTreeMap<ServiceName, UnitState>>> + Send;
}

#[derive(Debug)]
enum Event {
    Systemd(Change),
    /// Some file may have changed.
    Files,
}

async fn run<C: Connect>(connect: C, shared: Arc<Shared>) {
    let mut failures = 0;
    loop {
        let why = match connect.connect().await {
            Ok((session, facts, tree)) => {
                let Err(why) = keep_up(&shared, session, facts, tree).await;
                why
            }
            Err(why) => why,
        };
        if shared.snapshot.borrow().link.is_online() {
            failures = 0;
        }
        let retry = Retry::after(&why);
        shared.edit(|s| {
            let since = match s.link {
                LinkState::Offline { since, .. } => since,
                _ => SystemTime::now(),
            };
            s.link = LinkState::Offline {
                since,
                why: Arc::new(why),
            };
        });
        shared.attempted();

        let pause = async {
            let Some((first, longest)) = retry.pauses else {
                return std::future::pending().await;
            };
            tokio::time::sleep((first * 2_u32.pow(failures.min(8))).min(longest)).await;
        };
        tokio::select! {
            () = pause => {}
            () = shared.retry.notified() => {}
            () = shared.followed.notified(), if retry.when_followed => {}
        }
        failures += 1;
    }
}

/// When to connect again without being asked to.
struct Retry {
    /// The first and the longest one. `None` if only a person can solve it, and
    /// has to say so with [`Machine::retry`].
    pauses: Option<(Duration, Duration)>,
    /// Whether to do it at once when someone wants to see the machine. Not
    /// where many attempts could lock us out.
    when_followed: bool,
}

impl Retry {
    fn after(why: &Error) -> Self {
        use SshProblem::{ChangedKey, Refused, UnknownKey};
        let (pauses, when_followed) = match why {
            Error::Ssh(UnknownKey(_) | ChangedKey(_)) => (None, false),
            Error::Ssh(Refused(_)) => (Some(RETRY_REFUSED), false),
            Error::Missing(_) => (None, true),
            _ => (Some(RETRY), true),
        };
        Self {
            pauses,
            when_followed,
        }
    }
}

/// Keeps the snapshot up to date until something fails, and says what. Any
/// failure counts as a lost connection: connecting again reads everything, so
/// nothing can stay wrong unnoticed.
async fn keep_up<S: Session>(
    shared: &Shared,
    mut session: S,
    facts: Facts,
    tree: Tree,
) -> Result<Infallible> {
    let mut stamp = tree.stamp.clone();
    let mut looked = Instant::now();
    let mut next = Snapshot::clone(&shared.snapshot.borrow());
    next.set_tree(tree);
    next.set_states(&session.states(&next.services()).await?);
    next.facts = Some(Arc::new(facts));
    next.link = LinkState::Online;
    shared.edit(|s| *s = next);
    shared.attempted();

    loop {
        let followed = shared.snapshot.receiver_count() > 0;
        let pause = if followed { LOOK_FOLLOWED } else { LOOK_ALONE };
        let first = tokio::select! {
            event = session.next() => event?,
            () = tokio::time::sleep_until(looked + pause) => Event::Files,
            // The pause is another one now.
            () = shared.followed.notified() => continue,
        };

        // Things rarely come alone. Taking all there is makes it one update.
        let (mut look, mut reloaded, mut states) = (false, false, Vec::new());
        let mut event = Some(first);
        while let Some(e) = event {
            match e {
                Event::Files => look = true,
                Event::Systemd(Change::Reloaded) => reloaded = true,
                Event::Systemd(Change::State {
                    service,
                    active,
                    sub,
                }) => states.push((service, active, sub)),
            }
            event = session.next_ready();
        }
        if !states.is_empty() {
            shared.edit(|s| {
                for (service, active, sub) in &states {
                    s.set_state(service, *active, sub);
                }
            });
        }
        if !look && !reloaded {
            continue;
        }

        // Nobody reloads systemd without a reason, and a changed file is the
        // usual one.
        let now = session.stamp().await?;
        looked = Instant::now();
        let tree = if now == stamp {
            None
        } else {
            let tree = session.read_tree().await?;
            stamp = tree.stamp.clone();
            Some(tree)
        };
        if tree.is_none() && !reloaded {
            continue;
        }
        let mut next = Snapshot::clone(&shared.snapshot.borrow());
        if let Some(tree) = tree {
            next.set_tree(tree);
        }
        next.set_states(&session.states(&next.services()).await?);
        shared.edit(|s| *s = next);
    }
}

struct Real {
    files: Files,
    /// The current connection, for [`Machine::systemd`]. Weak, so that it ends
    /// with its session.
    current: watch::Sender<Weak<Systemd>>,
}

struct RealSession {
    systemd: Arc<Systemd>,
    changes: Changes,
    files: Files,
    /// Where the quadlets are, if that is on this machine.
    here: Option<PathBuf>,
    watch: Option<FolderWatch>,
}

impl Connect for Real {
    type Session = RealSession;

    async fn connect(&self) -> Result<(RealSession, Facts, Tree)> {
        // First and alone: over SSH, what follows shares its connection.
        let systemd = Arc::new(Systemd::connect(self.files.transport()).await?);
        let changes = systemd.changes().await?;
        let mut session = RealSession {
            systemd,
            changes,
            files: self.files.clone(),
            here: self.files.local_folder().await?,
            watch: None,
        };
        let (facts, tree) = tokio::try_join!(self.files.transport().facts(), session.read_tree())?;
        self.current.send_replace(Arc::downgrade(&session.systemd));
        Ok((session, facts, tree))
    }
}

impl Session for RealSession {
    async fn next(&mut self) -> Result<Event> {
        let touched = async {
            match &mut self.watch {
                Some(watch) => watch.touched().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            change = self.changes.next() => match change {
                Some(change) => Ok(Event::Systemd(change)),
                None => {
                    // Says why, once the connection has ended as well.
                    let why = tokio::time::timeout(LAST_WORDS, self.systemd.lost());
                    Err(why.await.unwrap_or_else(|_| Error::Unexpected {
                        what: "systemd".to_string(),
                        detail: "it stopped reporting changes".to_string(),
                    }))
                }
            },
            why = self.systemd.lost() => Err(why),
            () = touched => Ok(Event::Files),
        }
    }

    fn next_ready(&mut self) -> Option<Event> {
        if let Some(change) = self.changes.next_ready() {
            return Some(Event::Systemd(change));
        }
        let touched = self.watch.as_mut().is_some_and(FolderWatch::was_touched);
        touched.then_some(Event::Files)
    }

    async fn stamp(&self) -> Result<Stamp> {
        self.files.stamp().await
    }

    async fn read_tree(&mut self) -> Result<Tree> {
        // Begun anew, for folders that were linked in since. And before
        // reading, or a change in between would go unnoticed.
        if let Some(folder) = &self.here {
            self.watch = FolderWatch::start(folder.clone()).await;
        }
        self.files.read_tree().await
    }

    async fn states(&self, services: &[ServiceName]) -> Result<BTreeMap<ServiceName, UnitState>> {
        self.systemd.states(services).await
    }
}

#[cfg(test)]
mod tests;
