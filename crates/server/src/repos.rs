//! Commits to the repositories that folders come from. Sooth has a clone of each, and
//! pushes from there; then the machine's own sync brings the change. So nothing on a
//! machine changes before the push has worked. Several machines can have folders from the
//! same repository, and a commit goes to all that use what it has changed.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use host::files::{FilePath, Revision};
use host::model::Snapshot;
use host::systemd::Active;
use quadlet::{FileName, FolderPath, QuadletFile};
use sync::Failure;
use sync::mirror::{Access, Author, Entry, Mirror, MirrorError, make_key};
use sync::setup::{self, Setup, repository, setup_of};
use tokio::sync::{OwnedMutexGuard, watch};

use crate::App;
use crate::beside::bad;
use crate::error::ApiError;
use crate::types::{ErrorBody, ErrorCode, FileText, GitTarget};
use crate::units::already_there;

impl From<MirrorError> for ApiError {
    fn from(error: MirrorError) -> Self {
        Self::new(ErrorCode::Git, error.to_string())
    }
}

fn not_written(e: &io::Error, path: &Path) -> ApiError {
    let message = format!("can't write to {}: {e}", path.display());
    ApiError::new(ErrorCode::Internal, message)
}

/// Where a commit is, once a machine was to get it.
#[derive(Debug, Clone)]
pub(crate) enum Way {
    There,
    /// It has synced, but not all is well.
    Problem(Failure),
    /// It isn't synced unless someone asks, and nobody has.
    Waits,
}

/// How bringing a commit to a machine went: `None` while nobody knows.
type Brought = Option<Result<Way, (ErrorCode, String)>>;

#[derive(Debug)]
pub(crate) struct Repos {
    clones: PathBuf,
    logins: PathBuf,
    /// `None` for what git has for the user.
    author: Mutex<Option<Author>>,
    /// One at a time for each clone, by its name.
    turns: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// By machine, sync and commit, for whoever asks how it went.
    brought: Mutex<HashMap<[String; 3], watch::Receiver<Brought>>>,
}

/// How many results are kept. Whoever wants one asks right away.
const KEPT: usize = 100;

/// Where a folder comes from.
#[derive(Debug, Clone)]
pub(crate) struct Source {
    pub(crate) sync: FileName,
    pub(crate) folder: FolderPath,
    pub(crate) setup: Setup,
}

/// A folder on a machine that a commit is for.
#[derive(Debug, Clone)]
pub(crate) struct Target {
    pub(crate) machine: String,
    pub(crate) source: Source,
}

impl From<&Target> for GitTarget {
    fn from(Target { machine, source }: &Target) -> Self {
        Self {
            machine: machine.clone(),
            sync: source.sync.to_string(),
            folder: source.folder.to_string(),
        }
    }
}

/// One that the server has.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Commit {
    pub(crate) id: String,
    /// What it's about, also if it was all there already.
    pub(crate) files: Vec<String>,
}

/// What to do to a file of the repository. The paths are those in there.
#[derive(Debug, Clone)]
pub(crate) enum Change {
    Write {
        path: String,
        /// `None` if there must not be one yet.
        based_on: Option<Revision>,
        text: String,
    },
    Remove {
        path: String,
        /// `None` if it doesn't matter, or if it isn't even in there.
        based_on: Option<Revision>,
    },
    Move {
        from: String,
        to: String,
        based_on: Option<Revision>,
    },
}

impl Change {
    /// Only that goes through a link. The others are about the link itself.
    fn written(&self) -> Option<&String> {
        match self {
            Self::Write { path, .. } => Some(path),
            Self::Remove { .. } | Self::Move { .. } => None,
        }
    }
}

impl Source {
    /// Of a file or folder in the quadlet folder.
    pub(crate) fn of(snapshot: &Snapshot, path: &str) -> Option<Self> {
        let folder = snapshot.synced(path)?;
        let (live, _) = snapshot.syncs().find(|(_, other)| *other == folder)?;
        Some(Self {
            sync: live.unit.name.clone(),
            setup: setup_of(live),
            folder,
        })
    }

    pub(crate) fn by_name(snapshot: &Snapshot, sync: &FileName) -> Option<Self> {
        let mut all = snapshot.syncs();
        let (live, folder) = all.find(|(live, _)| live.unit.name == *sync)?;
        Some(Self {
            sync: sync.clone(),
            setup: setup_of(live),
            folder,
        })
    }

    /// Where a file of the quadlet folder is in the repository.
    pub(crate) fn path(&self, path: &FilePath) -> Result<String, ApiError> {
        let inside = path.as_str().strip_prefix(self.folder.as_str());
        let inside = inside.and_then(|rest| rest.strip_prefix('/'));
        let inside = inside.ok_or_else(|| {
            let folder = &self.folder;
            bad(format!("{path} isn't in {folder}, which comes from git"))
        })?;
        Ok(match self.setup.path.as_str() {
            "" => inside.to_string(),
            folder => format!("{folder}/{inside}"),
        })
    }
}

/// As for the editor: an env file has other rules.
fn shown(path: &str, text: String) -> FileText {
    match FilePath::parse(path) {
        Some(path) if path.is_quadlet() || path.is_drop_in() => {
            FileText::from(&QuadletFile::parse(&text))
        }
        _ => FileText::env(text),
    }
}

impl Repos {
    pub(crate) fn new(config: &Path, author: Option<Author>) -> Self {
        let clones = dirs::cache_dir().unwrap_or_default().join("sooth/git");
        let logins = config.parent().unwrap_or(Path::new("")).join("git");
        let repos = Self::at(clones, logins);
        repos.set_author(author);
        repos
    }

    fn at(clones: PathBuf, logins: PathBuf) -> Self {
        Self {
            clones,
            logins,
            author: Mutex::default(),
            turns: Mutex::default(),
            brought: Mutex::default(),
        }
    }

    /// For the clone and the login of a repository. Different ones for each, because a
    /// key can often be for one repository only.
    fn name(remote: &str) -> String {
        let plain = |c: char| match c.is_ascii_alphanumeric() || c == '.' {
            true => c,
            false => '-',
        };
        let (_, end) = remote.rsplit_once('@').unwrap_or(("", remote));
        let end = end.trim_start_matches("https://").trim_end_matches(".git");
        let words: String = end.chars().map(plain).take(60).collect();
        let hash = Revision::of(remote);
        format!(
            "{}-{}",
            words.trim_matches(['-', '.']),
            &hash.as_str()[..10]
        )
    }

    fn login(&self, remote: &str, what: &str) -> PathBuf {
        self.logins.join(format!("{}.{what}", Self::name(remote)))
    }

    /// The key or the token that sooth has just for this repository.
    pub(crate) fn access(&self, remote: &str) -> Access {
        let there = |what| Some(self.login(remote, what)).filter(|path| path.exists());
        Access {
            key: there("key"),
            token: there("token"),
        }
    }

    fn mirror(&self, remote: &str) -> Mirror {
        let folder = self.clones.join(format!("{}.git", Self::name(remote)));
        Mirror::new(folder, remote, self.access(remote)).by(self.author())
    }

    pub(crate) fn author(&self) -> Option<Author> {
        let author = self.author.lock();
        author.unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub(crate) fn set_author(&self, author: Option<Author>) {
        *self.author.lock().unwrap_or_else(PoisonError::into_inner) = author;
    }

    /// The clone, for as long as one keeps the second one.
    pub(crate) async fn turn(&self, remote: &str) -> (Mirror, OwnedMutexGuard<()>) {
        let turn = {
            let mut turns = self.turns.lock().unwrap_or_else(PoisonError::into_inner);
            turns.entry(Self::name(remote)).or_default().clone()
        };
        let turn = turn.lock_owned().await;
        (self.mirror(remote), turn)
    }

    fn folder_for_logins(&self) -> Result<(), ApiError> {
        let made = fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.logins);
        made.map_err(|e| not_written(&e, &self.logins))
    }

    /// Makes a key for this repository, unless there is one.
    pub(crate) async fn make_key(&self, remote: &str) -> Result<(), ApiError> {
        self.forget(remote, "token")?;
        if self.access(remote).key.is_some() {
            return Ok(());
        }
        self.folder_for_logins()?;
        Ok(make_key(&self.login(remote, "key")).await?)
    }

    pub(crate) fn public_key(&self, remote: &str) -> Option<String> {
        self.access(remote).key?;
        let text = fs::read_to_string(self.login(remote, "key.pub")).ok()?;
        Some(text.trim().to_string())
    }

    pub(crate) fn set_token(&self, remote: &str, token: &str) -> Result<(), ApiError> {
        self.folder_for_logins()?;
        let path = self.login(remote, "token");
        let new = path.with_extension("new");
        let write = || {
            let mut options = OpenOptions::new();
            options.write(true).create(true).truncate(true).mode(0o600);
            let mut file = options.open(&new)?;
            file.write_all(token.as_bytes())?;
            file.sync_all()?;
            fs::rename(&new, &path)
        };
        write().map_err(|e| not_written(&e, &path))
    }

    /// Goes back to what git does for the user.
    pub(crate) fn forget_login(&self, remote: &str) -> Result<(), ApiError> {
        for what in ["key", "key.pub", "token"] {
            self.forget(remote, what)?;
        }
        Ok(())
    }

    fn forget(&self, remote: &str, what: &str) -> Result<(), ApiError> {
        let path = self.login(remote, what);
        match fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(not_written(&e, &path)),
            _ => Ok(()),
        }
    }

    /// Commits and pushes. Files are only replaced if they are still what somebody has
    /// looked at. If others push at the same time, it's done anew on top of theirs.
    pub(crate) async fn commit(
        &self,
        setup: &Setup,
        changes: &[Change],
        message: &str,
    ) -> Result<Commit, ApiError> {
        let message = message.trim();
        if message.is_empty() {
            return Err(bad("a commit needs a message"));
        }
        let message = format!("{message}\n");
        let (mirror, _turn) = self.turn(&setup.remote).await;
        for _ in 0..3 {
            let tip = mirror.fetch(&setup.branch).await?;
            let mut files = Vec::new();
            for change in changes {
                files.extend(apply(&mirror, &tip, change).await?);
            }
            let mut paths: Vec<_> = files.iter().map(|(entry, _)| entry.path.clone()).collect();
            // Somebody may still want to have what was there already.
            for path in changes.iter().filter_map(Change::written) {
                paths.push(mirror.entry(&tip, path, true).await?.path);
            }
            let id = mirror.commit(&tip, &files, &message).await?;
            if id == tip || mirror.push(&id, &setup.branch).await? {
                return Ok(Commit { id, files: paths });
            }
        }
        let message = "others are pushing to this branch all the time. Try again";
        Err(ApiError::new(ErrorCode::Git, message))
    }

    /// Whether these are the same file by now, maybe through a link.
    pub(crate) async fn is_same(
        &self,
        setup: &Setup,
        one: &str,
        other: &str,
    ) -> Result<bool, ApiError> {
        let (mirror, _turn) = self.turn(&setup.remote).await;
        let tip = mirror.fetch(&setup.branch).await?;
        let one = mirror.entry(&tip, one, true).await?;
        Ok(one.path == mirror.entry(&tip, other, true).await?.path)
    }

    /// The other folders that have any of these files of the repository, on all machines.
    /// Of one that is offline it counts what was last seen.
    pub(crate) async fn others(&self, app: &App, at: &Target, commit: &Commit) -> Vec<Target> {
        let mirror = self.mirror(&at.source.setup.remote);
        let machines = app.machines.list().borrow().clone();
        let all = machines.iter().flat_map(|(id, one)| {
            let snapshot = one.machine.snapshot();
            same_source(at, id.as_str(), &snapshot)
        });
        let mut found = Vec::new();
        for target in all.collect::<Vec<_>>() {
            let folder = &target.source.setup.path;
            match mirror.uses(&commit.id, folder, &commit.files).await {
                Ok(false) => {}
                Ok(true) => found.push(target),
                Err(why) => {
                    // It gets the commit with its timer.
                    let Target { machine, source } = &target;
                    tracing::warn!(%machine, folder = %source.folder, %why, "can't tell if it uses it");
                }
            }
        }
        found
    }

    /// Has machines get a commit, in the background: it's finished whether or not anyone
    /// waits for it. The first is where it was made.
    pub(crate) fn bring(app: &Arc<App>, targets: &[Target], commit: &str) {
        for (i, target) in targets.iter().enumerate() {
            Self::bring_one(app, target, &targets[0].source.setup, commit, i == 0);
        }
    }

    /// Has all others that use the same files get a commit, in the background.
    pub(crate) async fn pass_on(app: &Arc<App>, at: &Target, commit: &Commit) {
        for target in app.repos.others(app, at, commit).await {
            Self::bring_one(app, &target, &at.source.setup, &commit.id, false);
        }
    }

    fn bring_one(app: &Arc<App>, target: &Target, setup: &Setup, commit: &str, asked: bool) {
        let (say, hear) = watch::channel(None);
        {
            let brought = app.repos.brought.lock();
            let mut brought = brought.unwrap_or_else(PoisonError::into_inner);
            if brought.len() >= KEPT {
                brought.retain(|_, one| one.borrow().is_none());
            }
            let sync = target.source.sync.to_string();
            brought.insert([target.machine.clone(), sync, commit.to_string()], hear);
        }
        let (app, target, setup) = (app.clone(), target.clone(), setup.clone());
        let commit = commit.to_string();
        tokio::spawn(async move {
            let done = match asked {
                true => app.repos.brought_to(&app, &target, &setup, &commit).await,
                false => app.repos.passed_on(&app, &target, &setup, &commit).await,
            };
            let Target { machine, source } = &target;
            let folder = &source.folder;
            match &done {
                Ok(Way::There) => tracing::info!(%machine, %folder, %commit, "the machine has it"),
                Ok(Way::Waits) => {
                    tracing::info!(%machine, %folder, %commit, "not synced: it has no timer");
                }
                Ok(Way::Problem(why)) => {
                    tracing::warn!(%machine, %folder, %commit, %why, "synced with a problem");
                }
                Err(why) => {
                    let why = why.message();
                    tracing::warn!(%machine, %folder, %commit, why, "not synced");
                }
            }
            let done = done.map_err(|why| {
                let ErrorBody { code, message, .. } = why.into();
                (code, message)
            });
            let _ = say.send(Some(done));
        });
    }

    /// For a folder that nobody has looked at. One without a timer is synced only if
    /// someone asks, and this isn't asking.
    async fn passed_on(
        &self,
        app: &App,
        target: &Target,
        setup: &Setup,
        commit: &str,
    ) -> Result<Way, ApiError> {
        let machine = app.machines.find(&target.machine)?;
        let all = setup::read(&machine).await?.into_iter();
        let found = all.into_iter().find(|one| one.file == target.source.sync);
        let timer = found.and_then(|found| found.timer);
        if timer.is_none_or(|timer| timer.active != Active::Active) {
            return Ok(Way::Waits);
        }
        self.brought_to(app, target, setup, commit).await
    }

    /// `setup` says where the commit was pushed to.
    pub(crate) async fn brought_to(
        &self,
        app: &App,
        target: &Target,
        setup: &Setup,
        commit: &str,
    ) -> Result<Way, ApiError> {
        let machine = app.machines.find(&target.machine)?;
        // The timer can still get in between, but hardly twice.
        for _ in 0..2 {
            let found = setup::run_anew(&machine, &target.source.sync).await?;
            if let Some(failure) = found.record.waiting.or(found.record.commit) {
                return Ok(Way::Problem(failure));
            }
            let there = found.state.commit.map(|commit| commit.id);
            if let Some(there) = there {
                if there == commit {
                    return Ok(Way::There);
                }
                // Somebody has pushed more since then.
                let (mirror, _turn) = self.turn(&setup.remote).await;
                let fetched = mirror.fetch(&setup.branch).await;
                if fetched.is_ok() && mirror.includes(&there, commit).await {
                    return Ok(Way::There);
                }
            }
        }
        let message = "it has synced, but doesn't have the new commit";
        Err(ApiError::new(ErrorCode::UnitFailed, message))
    }

    /// How [`Self::bring`] went. `None` if that isn't known.
    pub(crate) fn outcome(&self, key: &[String; 3]) -> Option<watch::Receiver<Brought>> {
        let brought = self.brought.lock();
        let brought = brought.unwrap_or_else(PoisonError::into_inner);
        brought.get(key).cloned()
    }
}

/// The folders of a machine that come from the same branch of the same repository, but
/// for this one.
fn same_source(at: &Target, machine: &str, snapshot: &Snapshot) -> Vec<Target> {
    let Setup { remote, branch, .. } = &at.source.setup;
    let wanted = repository(remote);
    let all = snapshot.syncs().map(|(live, folder)| Target {
        machine: machine.to_string(),
        source: Source {
            sync: live.unit.name.clone(),
            setup: setup_of(live),
            folder,
        },
    });
    all.filter(|target| {
        let Source { sync, setup, .. } = &target.source;
        let is_it = target.machine == at.machine && *sync == at.source.sync;
        !is_it && setup.branch == *branch && repository(&setup.remote) == wanted
    })
    .collect()
}

/// The error has what the repository has now.
fn conflict(path: &str, current: Option<String>) -> ApiError {
    let message = match current {
        Some(_) => format!("{path} was changed in the repository meanwhile"),
        None => format!("there is no {path} in the repository"),
    };
    ApiError::conflict(message, current.map(|text| shown(path, text)))
}

type Files = Vec<(Entry, Option<String>)>;

/// What a change means for the files of a commit.
async fn apply(mirror: &Mirror, tip: &str, change: &Change) -> Result<Files, ApiError> {
    let is_same = |text: &str, based_on: &Option<Revision>| {
        let based_on = based_on.as_ref();
        based_on.is_none_or(|revision| *revision == Revision::of(text))
    };
    match change {
        Change::Write {
            path,
            based_on,
            text,
        } => {
            // Through a link, as on a machine.
            let entry = mirror.entry(tip, path, true).await?;
            match &entry.text {
                // An earlier attempt whose answer got lost.
                Some(there) if there == text => return Ok(Vec::new()),
                Some(_) if based_on.is_none() => return Err(already_there(path)),
                Some(there) if !is_same(there, based_on) => {
                    return Err(conflict(path, Some(there.clone())));
                }
                None if based_on.is_some() => return Err(conflict(path, None)),
                _ => {}
            }
            Ok(vec![(entry, Some(text.clone()))])
        }
        Change::Remove { path, based_on } => {
            let there = mirror.entry(tip, path, true).await?.text;
            match there {
                Some(there) if !is_same(&there, based_on) => Err(conflict(path, Some(there))),
                // It's about the link, if it's one.
                Some(_) => Ok(vec![(mirror.entry(tip, path, false).await?, None)]),
                None if based_on.is_some() => Err(conflict(path, None)),
                None => Ok(Vec::new()),
            }
        }
        Change::Move { from, to, based_on } => {
            let old = mirror.entry(tip, from, true).await?;
            let Some(text) = old.text else {
                return Err(match based_on {
                    Some(_) => conflict(from, None),
                    None => bad(format!(
                        "{from} isn't in the repository, so it can't move along"
                    )),
                });
            };
            if !is_same(&text, based_on) {
                return Err(conflict(from, Some(text)));
            }
            let new = mirror.entry(tip, to, true).await?;
            if new.text.is_some() {
                return Err(already_there(to));
            }
            let old = mirror.entry(tip, from, false).await?;
            Ok(vec![(old, None), (new, Some(text))])
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    use super::*;

    fn git(folder: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .arg("-C")
            .arg(folder)
            .args(args)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{said}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    /// A server with `nas/web.container` and `nas/web.env`.
    fn place() -> (tempfile::TempDir, Repos, Setup) {
        let home = tempfile::tempdir().unwrap();
        let origin = home.path().join("origin");
        fs::create_dir_all(origin.join("nas")).unwrap();
        git(&origin, &["init", "--quiet", "--initial-branch=main"]);
        fs::write(origin.join("nas/web.container"), "1").unwrap();
        fs::write(origin.join("nas/web.env"), "A=1").unwrap();
        git(&origin, &["add", "--all"]);
        git(&origin, &["commit", "--quiet", "--message=x"]);
        git(&origin, &["checkout", "--quiet", "-b", "other"]);
        let repos = Repos::at(home.path().join("clones"), home.path().join("logins"));
        let setup = Setup {
            remote: origin.to_string_lossy().into_owned(),
            branch: "main".to_string(),
            path: "nas".to_string(),
            secret: None,
        };
        (home, repos, setup)
    }

    fn write(path: &str, based_on: Option<&str>, text: &str) -> Change {
        Change::Write {
            path: path.to_string(),
            based_on: based_on.map(Revision::of),
            text: text.to_string(),
        }
    }

    #[tokio::test]
    async fn only_what_was_looked_at_is_replaced() {
        let (home, repos, setup) = place();
        let origin = home.path().join("origin");
        let commit = async |change: Change| {
            let done = repos.commit(&setup, &[change], "change").await;
            done.map_err(|why| (ErrorBody::from(why).code, ()).0)
        };
        let web = "nas/web.container";
        commit(write(web, Some("1"), "2")).await.unwrap();
        assert_eq!(git(&origin, &["show", "main:nas/web.container"]), "2");
        let stale = commit(write(web, Some("1"), "3")).await;
        assert_eq!(stale, Err(ErrorCode::Conflict));
        // The answer to the first one may have been lost.
        commit(write(web, Some("1"), "2")).await.unwrap();
        assert_eq!(commit(write(web, None, "3")).await, Err(ErrorCode::Exists));
        let gone = commit(write("nas/no.container", Some("1"), "3")).await;
        assert_eq!(gone, Err(ErrorCode::Conflict));
        let changes = [write(web, None, "3")];
        let blank = repos.commit(&setup, &changes, " \n");
        assert_eq!(
            blank.await.unwrap_err().message(),
            "a commit needs a message"
        );
    }

    #[tokio::test]
    async fn moving_and_removing() {
        let (home, repos, setup) = place();
        let origin = home.path().join("origin");
        let to = |name: &str| format!("nas/web/{name}");
        let moved = |name: &str, based_on: Option<&str>| Change::Move {
            from: format!("nas/{name}"),
            to: to(name),
            based_on: based_on.map(Revision::of),
        };
        // One that is only on the machine would be left behind.
        let changes = [moved("web.container", Some("1")), moved("other.env", None)];
        let why = repos.commit(&setup, &changes, "move").await.unwrap_err();
        assert!(why.message().contains("other.env"), "{}", why.message());
        let changes = [moved("web.container", Some("1")), moved("web.env", None)];
        repos.commit(&setup, &changes, "move").await.unwrap();
        let files = |branch| git(&origin, &["ls-tree", "-r", "--name-only", branch]);
        assert_eq!(files("main"), "nas/web/web.container\nnas/web/web.env");

        let remove = |name: &str, based_on: Option<&str>| Change::Remove {
            path: to(name),
            based_on: based_on.map(Revision::of),
        };
        let changes = [
            remove("web.container", Some("1")),
            remove("other.env", None),
        ];
        repos.commit(&setup, &changes, "remove").await.unwrap();
        assert_eq!(files("main"), "nas/web/web.env");
    }

    #[tokio::test]
    async fn logins_are_for_one_repository_and_nobody_else() {
        let (_home, repos, _) = place();
        let (one, other) = ("https://me@example.com/a.git", "https://example.com/b.git");
        assert!(Repos::name(one).starts_with("example.com-a-"));
        repos.set_token(one, "se cret").unwrap();
        let path = repos.access(one).token.unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "se cret");
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
        assert_eq!(repos.access(other), Access::default());

        repos.make_key(one).await.unwrap();
        let key = repos.public_key(one).unwrap();
        assert!(key.starts_with("ssh-ed25519 "));
        assert_eq!(repos.access(one).token, None);
        repos.make_key(one).await.unwrap();
        assert_eq!(repos.public_key(one).unwrap(), key);
        repos.forget_login(one).unwrap();
        assert_eq!(repos.access(one), Access::default());
    }

    #[tokio::test]
    async fn what_a_commit_is_about() {
        let (home, repos, setup) = place();
        let origin = home.path().join("origin");
        git(&origin, &["checkout", "--quiet", "main"]);
        std::os::unix::fs::symlink("../nas/web.env", origin.join("nas/also.env")).unwrap();
        git(&origin, &["add", "--all"]);
        git(&origin, &["commit", "--quiet", "--message=x"]);
        git(&origin, &["checkout", "--quiet", "other"]);
        for _ in 0..2 {
            // The second time it's there already, but somebody still wants to have it.
            let change = write("nas/also.env", Some("A=1"), "A=2");
            let commit = repos.commit(&setup, &[change], "change").await.unwrap();
            assert!(commit.files.contains(&"nas/web.env".to_string()));
            assert_eq!(commit.id, git(&origin, &["rev-parse", "main"]));
        }
        // What the link leads to stays, so who has that has nothing to do.
        let remove = Change::Remove {
            path: "nas/also.env".to_string(),
            based_on: Some(Revision::of("A=2")),
        };
        let commit = repos.commit(&setup, &[remove], "remove").await.unwrap();
        assert_eq!(commit.files, ["nas/also.env"]);
        git(&origin, &["checkout", "--quiet", "main"]);
        std::os::unix::fs::symlink("../nas/web.env", origin.join("nas/also.env")).unwrap();
        git(&origin, &["add", "--all"]);
        git(&origin, &["commit", "--quiet", "--message=y"]);
        git(&origin, &["checkout", "--quiet", "other"]);
        let same = async |one, other| repos.is_same(&setup, one, other).await.unwrap();
        assert!(same("nas/also.env", "nas/web.env").await);
        assert!(!same("nas/web.container", "nas/web.env").await);
    }

    #[test]
    fn who_has_the_same_source() {
        let sync = |remote: &str, branch: &str, folder: &str| {
            format!(
                "[Container]\nEnvironment=SYNC_REMOTE={remote}\nEnvironment=SYNC_BRANCH={branch}\n\
                 Environment=SYNC_FOLDER={folder}\n"
            )
        };
        let snapshot = crate::testing::snapshot(&[
            (
                "sooth",
                "a.container",
                &sync("git@x.example:me/f.git", "main", "a"),
            ),
            (
                "sooth",
                "b.container",
                &sync("https://x.example/me/f", "main", "b"),
            ),
            (
                "sooth",
                "c.container",
                &sync("https://x.example/me/f", "try", "c"),
            ),
            (
                "sooth",
                "d.container",
                &sync("https://x.example/me/g", "main", "d"),
            ),
        ]);
        let at = Target {
            machine: "nas".to_string(),
            source: Source::of(&snapshot, "a").unwrap(),
        };
        let folders = |machine: &str| {
            let all = same_source(&at, machine, &snapshot).into_iter();
            all.map(|target| target.source.folder.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(folders("nas"), ["b"]);
        assert_eq!(folders("box"), ["a", "b"]);
    }

    #[test]
    fn paths_in_the_repository() {
        let sync = "[Container]\nEnvironment=SYNC_REMOTE=https://a.example/b\n\
             Environment=SYNC_BRANCH=main\nEnvironment=SYNC_FOLDER=media\n";
        let with_path = format!("{sync}Environment=SYNC_PATH=machines/nas/\n");
        for (text, wanted) in [
            (sync, "tv/x.container"),
            (&with_path, "machines/nas/tv/x.container"),
        ] {
            let snapshot = crate::testing::snapshot(&[("sooth", "media-sync.container", text)]);
            let source = Source::of(&snapshot, "media/tv/x.container").unwrap();
            let path = |path: &str| source.path(&FilePath::parse(path).unwrap());
            assert_eq!(path("media/tv/x.container").unwrap(), wanted);
            assert!(path("media2/x.container").is_err());
            assert!(Source::of(&snapshot, "media2/x.container").is_none());
        }
    }
}
