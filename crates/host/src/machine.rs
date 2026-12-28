//! Keeping a [`Snapshot`] of a machine up to date.
//!
//! One task per machine reads everything when it connects, and from then on
//! follows what systemd reports and what happens to the files. Nothing else
//! writes to the snapshot. When the connection is lost the task keeps trying,
//! and then reads everything again, because what happened meanwhile was never
//! reported.

use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, SystemTime};

use quadlet::{FolderPath, ServiceName, Unit};
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::alerts::{self, Alerts, Target};
use crate::facts::Facts;
use crate::files::{FilePath, Files, Revision, Stamp, Tree, WriteError};
use crate::model::{LinkState, LiveUnit, Snapshot, Update};
use crate::supplies::{Login, Reading, Supplies};
use crate::systemd::{Action, Active, Change, Changes, Systemd, UnitState};
use crate::watch::FolderWatch;
use crate::{Cmd, Error, Result, SshProblem, Transport, environment};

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

/// Why a change to a quadlet didn't work, or not completely.
#[derive(Debug, thiserror::Error)]
pub enum ChangeError {
    /// The file is as it was.
    #[error(transparent)]
    Write(#[from] WriteError),
    /// The service has to stop before its file can go, and didn't. The file is
    /// as it was.
    #[error("{0}")]
    NotStopped(String),
    /// The file is changed, but systemd goes on with what it knew.
    #[error(transparent)]
    NotReloaded(Error),
    /// Nothing was changed.
    #[error("the folder {0} comes from git, so change it there")]
    Synced(FolderPath),
}

/// What is on a machine that was only looked at.
#[derive(Debug)]
pub struct Found {
    pub facts: Facts,
    pub quadlets: usize,
}

/// A machine, and all that is known about it. Followed until this is dropped.
#[derive(Debug)]
pub struct Machine {
    files: Files,
    shared: Arc<Shared>,
    systemd: watch::Receiver<Weak<Systemd>>,
    /// `None` once it's stopped.
    task: Mutex<Option<JoinHandle<()>>>,
}

impl Machine {
    /// Connects once and looks around, in the same way as when it's followed.
    /// To find out whether that would work.
    pub async fn look(files: &Files) -> Result<Found> {
        // First and alone: over SSH, what follows shares its connection.
        let _systemd = Systemd::connect(files.transport()).await?;
        let (facts, tree) = tokio::try_join!(files.transport().facts(), files.read_tree())?;
        Ok(Found {
            facts,
            quadlets: tree.units.len(),
        })
    }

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
            task: Mutex::new(Some(tokio::spawn(run(connect, shared.clone())))),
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
    /// says which. If it's connected, only its facts are read again: nothing
    /// tells us when podman is installed, for example.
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

    /// Writes a file, as [`Files::write`] does. If it's a quadlet or a drop-in,
    /// systemd reads its units again, and this comes back once the snapshot has
    /// the new text.
    pub async fn save(
        &self,
        path: &FilePath,
        text: &str,
        based_on: Option<&Revision>,
    ) -> Result<(), ChangeError> {
        // Others, such as env files, may well be only on the machine.
        if path.is_quadlet() || path.is_drop_in() {
            self.not_synced(path.as_str())?;
        }
        let systemd = self.systemd().map_err(WriteError::from)?;
        let follower = self.follow();
        self.files.write(path, text, based_on).await?;
        if path.is_drop_in() {
            let is_shown = |s: &Snapshot| s.folder.drop_ins.get(path).is_some_and(|t| t == text);
            return reload(&systemd, follower, is_shown).await;
        }
        if !path.is_quadlet() {
            return Ok(());
        }
        reload(&systemd, follower, |snapshot| {
            unit_at(snapshot, path).is_some_and(|unit| unit.file.to_string() == text)
        })
        .await
    }

    /// Removes a file that isn't a quadlet: a drop-in or an env file.
    pub async fn remove_beside(
        &self,
        path: &FilePath,
        based_on: &Revision,
    ) -> Result<(), ChangeError> {
        if path.is_drop_in() {
            self.not_synced(path.as_str())?;
        }
        let systemd = self.systemd().map_err(WriteError::from)?;
        let follower = self.follow();
        self.files.remove(path, based_on, &[]).await?;
        if !path.is_drop_in() {
            return Ok(());
        }
        reload(&systemd, follower, |s| {
            !s.folder.drop_ins.contains_key(path)
        })
        .await
    }

    /// Renames a folder and everything in it. Services stay the same.
    pub async fn rename_folder(
        &self,
        folder: &FolderPath,
        to: &FolderPath,
    ) -> Result<(), ChangeError> {
        self.none_synced_in(folder)?;
        self.not_synced(to.as_str())?;
        let systemd = self.systemd().map_err(WriteError::from)?;
        let follower = self.follow();
        let renamed = self.files.rename_folder(folder, to).await;
        renamed.map_err(WriteError::from)?;
        reload(&systemd, follower, |s| {
            s.folder.folders.contains(to) && !s.folder.folders.contains(folder)
        })
        .await
    }

    /// Removes a folder if nothing is in it. systemd has no use for hearing of
    /// it, but its answer is what makes us look at the files again.
    pub async fn remove_folder(&self, folder: &FolderPath) -> Result<(), ChangeError> {
        self.none_synced_in(folder)?;
        let systemd = self.systemd().map_err(WriteError::from)?;
        let follower = self.follow();
        let removed = self.files.remove_folder(folder).await;
        removed.map_err(WriteError::from)?;
        reload(&systemd, follower, |s| !s.folder.folders.contains(folder)).await
    }

    /// Puts a quadlet into another folder, with what goes `along`. Its service
    /// stays the same, and goes on if it runs.
    pub async fn move_to(
        &self,
        path: &FilePath,
        to: &FilePath,
        based_on: &Revision,
        along: &[(FilePath, FilePath)],
    ) -> Result<(), ChangeError> {
        self.not_synced(path.as_str())?;
        self.not_synced(to.as_str())?;
        let systemd = self.systemd().map_err(WriteError::from)?;
        let follower = self.follow();
        self.files.rename(path, to, based_on, along).await?;
        reload(&systemd, follower, |snapshot| {
            unit_at(snapshot, to).is_some()
        })
        .await
    }

    /// Stops a quadlet's service and removes the file, and what goes `along`.
    /// In this order, because without the file systemd doesn't know how to stop
    /// it properly.
    pub async fn remove(
        &self,
        live: &LiveUnit,
        based_on: &Revision,
        along: &[FilePath],
    ) -> Result<(), ChangeError> {
        let path = FilePath::of(&live.unit);
        self.not_synced(path.as_str())?;
        let systemd = self.systemd().map_err(WriteError::from)?;
        // Nothing should stop for a file that stays.
        let current = self.files.read(&path).await.map_err(WriteError::from)?;
        if current.as_deref().map(Revision::of).as_ref() != Some(based_on) {
            return Err(WriteError::Conflict { current }.into());
        }
        // Without a state there is nothing to stop: it's a template, say.
        if live.state.is_some() {
            stop(&systemd, &live.service).await?;
        }
        let follower = self.follow();
        self.files.remove(&path, based_on, along).await?;
        reload(&systemd, follower, |snapshot| {
            unit_at(snapshot, &path).is_none()
        })
        .await
    }

    /// Makes a secret, or gives one another value if `replace` says so. Neither
    /// this nor any other change here restarts anything.
    pub async fn set_secret(&self, name: &str, value: &str, replace: bool) -> Result<()> {
        let old = |s: &Supplies| s.secrets.iter().find(|s| s.name == name).cloned();
        let before = self.snapshot().supplies.as_deref().and_then(old);
        let replaced = before.as_ref().filter(|_| replace);
        let transport = self.transport()?;
        transport.set_secret(name, value, replaced).await?;
        self.shown(|s| old(s).is_some_and(|now| before.as_ref() != Some(&now)))
            .await;
        Ok(())
    }

    /// The value of a secret. It's kept nowhere.
    pub async fn secret_value(&self, name: &str) -> Result<String> {
        self.transport()?.secret_value(name).await
    }

    pub async fn remove_secret(&self, name: &str) -> Result<()> {
        self.transport()?.remove_secret(name).await?;
        self.shown(|s| s.secrets.iter().all(|s| s.name != name))
            .await;
        Ok(())
    }

    /// Logs in to a registry, for good. Podman asks the registry first.
    pub async fn log_in(&self, registry: &str, user: &str, password: &str) -> Result<()> {
        self.transport()?.log_in(registry, user, password).await?;
        let is_it = |l: &Login| l.registry == registry && l.saved && !l.session;
        self.shown(|s| {
            let login = s.logins.iter().find(|l| is_it(l));
            login.is_some_and(|l| l.user.as_deref() == Some(user))
        })
        .await;
        Ok(())
    }

    pub async fn log_out(&self, login: &Login) -> Result<()> {
        self.transport()?.log_out(login).await?;
        self.shown(|s| s.logins.iter().all(|l| l.registry != login.registry))
            .await;
        Ok(())
    }

    /// Gives a variable a value, or none, in the file sooth writes. Systemd knows
    /// it at once, and services when they start the next time. For systemd an
    /// empty value is none.
    pub async fn set_variable(&self, name: &str, value: Option<&str>) -> Result<(), ChangeError> {
        let systemd = self.systemd().map_err(WriteError::from)?;
        let folder = self.files.transport().environment_folder().await;
        let folder = folder.map_err(WriteError::from)?;
        let files = Files::at(self.files.transport().clone(), &folder);
        let Some(path) = FilePath::parse(environment::FILE) else {
            return Ok(());
        };
        let old = files.read(&path).await.map_err(WriteError::from)?;
        let text = old.as_deref().unwrap_or_default();
        let new = match value {
            Some(value) => environment::with(text, name, value),
            None => environment::without(text, name),
        };
        if new != text {
            let revision = old.as_deref().map(Revision::of);
            files.write(&path, &new, revision.as_ref()).await?;
        }
        // One that a program has set over D-Bus would win over the file.
        let unset = systemd.unset_variable(name).await;
        unset.map_err(ChangeError::NotReloaded)?;
        reload(&systemd, self.follow(), |s| {
            let now = s.reading.as_ref().and_then(|r| r.environment.get(name));
            now.map(String::as_str) == value
        })
        .await
    }

    /// Whether the machine tells someone when a quadlet's service fails.
    pub async fn alerts(&self) -> Result<Alerts> {
        let installed = self.transport()?.read_alerts().await?;
        Ok(installed.with(&self.snapshot()))
    }

    /// Turns alerts on, or makes them go somewhere else. That counts at once, also
    /// for what runs already. Without `to` they go where they went, and only the
    /// rest is written anew.
    pub async fn set_alerts(&self, to: Option<&Target>) -> Result<(), ChangeError> {
        let systemd = self.systemd().map_err(WriteError::from)?;
        let transport = self.files.transport();
        let installed = transport.read_alerts().await.map_err(WriteError::from)?;
        alerts::needs_curl(&installed).map_err(WriteError::from)?;
        let known = installed.to();
        let to = to.or(known.as_ref()).ok_or_else(|| {
            WriteError::from(Error::Unexpected {
                what: "alert.conf".to_string(),
                detail: "it doesn't say where alerts go".to_string(),
            })
        })?;
        let written = transport.write_alerts(to).await;
        written.map_err(WriteError::from)?;
        let follower = self.follow();
        let default = |s: &Snapshot, path: &FilePath| s.folder.drop_ins.get(path).cloned();
        for path in alerts::drop_ins() {
            let there = default(&self.snapshot(), &path);
            if there.as_deref() != Some(alerts::DROP_IN_TEXT) {
                let based_on = there.as_deref().map(Revision::of);
                let write = self
                    .files
                    .write(&path, alerts::DROP_IN_TEXT, based_on.as_ref());
                write.await?;
            }
        }
        reload(&systemd, follower, |s| {
            let mut all = alerts::drop_ins();
            all.all(|path| default(s, &path).as_deref() == Some(alerts::DROP_IN_TEXT))
        })
        .await
    }

    /// Turns alerts off, and removes all that belongs to them.
    pub async fn remove_alerts(&self) -> Result<(), ChangeError> {
        let systemd = self.systemd().map_err(WriteError::from)?;
        let follower = self.follow();
        for path in alerts::drop_ins() {
            let there = self.snapshot().folder.drop_ins.get(&path).cloned();
            if let Some(text) = there {
                self.files.remove(&path, &Revision::of(&text), &[]).await?;
            }
        }
        let deleted = self.files.transport().delete_alerts().await;
        deleted.map_err(WriteError::from)?;
        reload(&systemd, follower, |s| {
            alerts::drop_ins().all(|path| !s.folder.drop_ins.contains_key(&path))
        })
        .await
    }

    /// Sends a message now. The error is what `curl` said.
    pub async fn test_alert(&self) -> Result<()> {
        self.transport()?.test_alert().await
    }

    /// Has the supplies read again, and waits until the change is in there.
    pub(crate) async fn shown(&self, is_shown: impl Fn(&Supplies) -> bool) {
        let follower = self.follow();
        self.shared.look.notify_one();
        wait_for(follower, |s| s.supplies.as_deref().is_some_and(&is_shown)).await;
    }

    /// To run something else. [`Error::Offline`] if there is no connection.
    pub fn transport(&self) -> Result<&Transport> {
        self.online()?;
        Ok(self.files.transport())
    }

    fn online(&self) -> Result<()> {
        let online = self.shared.snapshot.borrow().link.is_online();
        (online && !*self.shared.stopped.borrow())
            .then_some(())
            .ok_or(Error::Offline)
    }

    /// Lets the user's services run while nobody is logged in, and start at boot.
    pub async fn enable_linger(&self) -> Result<()> {
        let enable = Cmd::script(
            "loginctl enable-linger",
            r#"exec loginctl enable-linger "$(id -un)""#,
        );
        self.transport()?.run(enable).await?;
        self.retry().await;
        Ok(())
    }

    /// Ends everything, including the connection. Whoever still has it finds it
    /// offline, and whoever follows it is told that this is the end.
    pub async fn stop(&self) {
        self.shared.stopped.send_replace(true);
        let task = self.task.lock().ok().and_then(|mut task| task.take());
        if let Some(task) = task {
            task.abort();
            let _ = task.await;
        }
        self.files.transport().close().await;
    }
}

pub(crate) async fn stop(systemd: &Systemd, service: &ServiceName) -> Result<(), ChangeError> {
    let not_stopped =
        |why: String| ChangeError::NotStopped(format!("{service} didn't stop: {why}"));
    let state = systemd.state(service).await;
    if state.map_err(WriteError::from)?.active == Active::Inactive {
        return Ok(());
    }
    let outcome = systemd.act(service, Action::Stop).await;
    let outcome = outcome.map_err(|e| not_stopped(e.to_string()))?;
    match outcome.problem {
        Some(problem) => Err(not_stopped(problem)),
        // Someone may have started it again meanwhile.
        None if outcome.state.active != Active::Inactive => {
            Err(not_stopped("it was started again".to_string()))
        }
        None => Ok(()),
    }
}

/// Makes systemd read its units again, and waits until the change is in the
/// snapshot too.
async fn reload(
    systemd: &Systemd,
    follower: Follower,
    is_shown: impl Fn(&Snapshot) -> bool,
) -> Result<(), ChangeError> {
    systemd.reload().await.map_err(ChangeError::NotReloaded)?;
    wait_for(follower, is_shown).await;
    Ok(())
}

async fn wait_for(mut follower: Follower, is_shown: impl Fn(&Snapshot) -> bool) {
    // Someone else may have changed it once more, so it can't be for ever.
    let shown =
        async { while !is_shown(follower.snapshot()) && follower.next().await.is_some() {} };
    let _ = tokio::time::timeout(SHOWN, shown).await;
}

fn unit_at<'a>(snapshot: &'a Snapshot, path: &FilePath) -> Option<&'a Unit> {
    let mut units = snapshot.units.values().map(|live| &*live.unit);
    units.find(|unit| FilePath::of(unit) == *path)
}

impl Drop for Machine {
    fn drop(&mut self) {
        if let Ok(Some(task)) = self.task.get_mut() {
            task.abort();
        }
    }
}

/// See [`Machine::follow`].
#[derive(Debug)]
pub struct Follower {
    receiver: watch::Receiver<Arc<Snapshot>>,
    stopped: watch::Receiver<bool>,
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
            tokio::select! {
                biased;
                changed = self.receiver.changed() => changed.ok()?,
                _ = self.stopped.wait_for(|stopped| *stopped) => return None,
            }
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
    /// The supplies may have changed.
    look: Notify,
    /// Goes up when an attempt to connect has worked or failed, or when the
    /// facts were read again.
    attempts: watch::Sender<u64>,
    /// For good.
    stopped: watch::Sender<bool>,
}

impl Shared {
    fn new() -> Self {
        Self {
            snapshot: watch::Sender::new(Arc::new(Snapshot::new())),
            followed: Notify::new(),
            retry: Notify::new(),
            look: Notify::new(),
            attempts: watch::Sender::new(0),
            stopped: watch::Sender::new(false),
        }
    }

    async fn retry(&self) {
        let mut attempts = self.attempts.subscribe();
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
        Follower {
            receiver,
            stopped: self.stopped.subscribe(),
            seen,
        }
    }

    /// Changes the snapshot. It gets a new number only if it's then different.
    fn edit(&self, edit: impl FnOnce(&mut Snapshot)) {
        self.snapshot.send_if_modified(|current| {
            let mut next = Snapshot::clone(current);
            edit(&mut next);
            let is_news = !next.changes_since(current).is_empty();
            next.rev += u64::from(is_news);
            *current = Arc::new(next);
            is_news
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
    /// What the supplies are read with, beside everything else.
    type Source: Source;

    fn source(&self) -> Self::Source;
    /// The next thing to happen, or why the connection was lost. Has to be
    /// safe to use in `select!`.
    fn next(&mut self) -> impl Future<Output = Result<Event>> + Send;
    /// The same, if it has already happened.
    fn next_ready(&mut self) -> Option<Event>;
    fn facts(&self) -> impl Future<Output = Result<Facts>> + Send;
    fn stamp(&self) -> impl Future<Output = Result<Stamp>> + Send;
    fn read_tree(&mut self) -> impl Future<Output = Result<Tree>> + Send;
    fn states(
        &self,
        services: &[ServiceName],
    ) -> impl Future<Output = Result<BTreeMap<ServiceName, UnitState>>> + Send;
}

trait Source: Send + Sync {
    /// `None` if nothing has changed since the `last` time. `images` are those
    /// whose ports someone wants to know.
    fn supplies(
        &self,
        images: BTreeSet<String>,
        last: Option<&Reading>,
    ) -> impl Future<Output = Result<Option<Reading>>> + Send;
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
                let source = session.source();
                let up = keep_up(&shared, session, facts, tree);
                tokio::select! {
                    Err(why) = up => why,
                    never = keep_supplied(&shared, source) => match never {},
                }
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

/// Keeps the supplies up to date. By itself, because podman can take long, and a
/// podman that doesn't work is no reason to know nothing else of a machine.
async fn keep_supplied<S: Source>(shared: &Shared, source: S) -> Infallible {
    let mut last: Option<Arc<Reading>> = None;
    loop {
        let images = shared.snapshot.borrow().images_to_ask();
        match source.supplies(images, last.as_deref()).await {
            Ok(None) => {}
            Ok(Some(new)) => last = Some(Arc::new(new)),
            Err(why) => {
                // The rest is as it was last seen.
                let mut old = last.as_deref().cloned().unwrap_or_default();
                old.problem = Some(why.to_string());
                last = Some(Arc::new(old));
            }
        }
        shared.edit(|s| s.supply(last.clone()));
        // Each look for changed files sets this off too.
        shared.look.notified().await;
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
    shared.edit(|s| s.take_over(next));
    shared.look.notify_one();
    shared.attempted();

    loop {
        let followed = shared.snapshot.receiver_count() > 0;
        let pause = if followed { LOOK_FOLLOWED } else { LOOK_ALONE };
        let first = tokio::select! {
            event = session.next() => event?,
            () = tokio::time::sleep_until(looked + pause) => Event::Files,
            // The pause is another one now.
            () = shared.followed.notified() => continue,
            () = shared.retry.notified() => {
                let facts = Arc::new(session.facts().await?);
                shared.edit(|s| s.facts = Some(facts));
                shared.look.notify_one();
                shared.attempted();
                continue;
            }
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

        shared.look.notify_one();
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
        shared.edit(|s| s.take_over(next));
        // Other quadlets can have other images.
        shared.look.notify_one();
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

struct RealSource {
    systemd: Arc<Systemd>,
    transport: Transport,
}

impl Source for RealSource {
    async fn supplies(
        &self,
        images: BTreeSet<String>,
        last: Option<&Reading>,
    ) -> Result<Option<Reading>> {
        let environment = self.systemd.environment().await?;
        self.transport.supplies(environment, images, last).await
    }
}

impl Session for RealSession {
    type Source = RealSource;

    fn source(&self) -> RealSource {
        RealSource {
            systemd: self.systemd.clone(),
            transport: self.files.transport().clone(),
        }
    }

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

    async fn facts(&self) -> Result<Facts> {
        self.files.transport().facts().await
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
