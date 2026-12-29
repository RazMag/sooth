//! Commits to the repositories that folders come from. Sooth has a clone of each, and
//! pushes from there; then the machine's own sync brings the change. So nothing on a
//! machine changes before the push has worked.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use host::files::{FilePath, Revision};
use host::model::Snapshot;
use quadlet::{FileName, FolderPath, QuadletFile};
use sync::Failure;
use sync::mirror::{Access, Author, Entry, Mirror, MirrorError, make_key};
use sync::setup::{self, Setup, setup_of};
use tokio::sync::{OwnedMutexGuard, watch};

use crate::App;
use crate::beside::bad;
use crate::error::ApiError;
use crate::types::{ErrorBody, ErrorCode, FileText};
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

/// How bringing a commit to a machine went: `None` while nobody knows.
type Brought = Option<Result<Option<Failure>, (ErrorCode, String)>>;

#[derive(Debug)]
pub(crate) struct Repos {
    clones: PathBuf,
    logins: PathBuf,
    /// `None` for what git has for the user.
    author: Mutex<Option<Author>>,
    /// One at a time for each clone, by its name.
    turns: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// By machine and commit, for whoever asks how it went.
    brought: Mutex<HashMap<(String, String), watch::Receiver<Brought>>>,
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
    ) -> Result<String, ApiError> {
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
            let commit = mirror.commit(&tip, &files, &message).await?;
            if commit == tip || mirror.push(&commit, &setup.branch).await? {
                return Ok(commit);
            }
        }
        let message = "others are pushing to this branch all the time. Try again";
        Err(ApiError::new(ErrorCode::Git, message))
    }

    /// Has the machine get a commit, in the background: it's finished whether or not
    /// anyone waits for it.
    pub(crate) fn bring(app: &Arc<App>, machine: &str, source: &Source, commit: &str) {
        let (say, hear) = watch::channel(None);
        {
            let brought = app.repos.brought.lock();
            let mut brought = brought.unwrap_or_else(PoisonError::into_inner);
            if brought.len() >= KEPT {
                brought.retain(|_, one| one.borrow().is_none());
            }
            brought.insert((machine.to_string(), commit.to_string()), hear);
        }
        let app = app.clone();
        let (machine, source, commit) = (machine.to_string(), source.clone(), commit.to_string());
        tokio::spawn(async move {
            let done = app.repos.brought_to(&app, &machine, &source, &commit).await;
            match &done {
                Ok(None) => tracing::info!(%machine, %commit, "the machine has it"),
                Ok(Some(why)) => tracing::warn!(%machine, %commit, %why, "synced with a problem"),
                Err(why) => tracing::warn!(%machine, %commit, why = why.message(), "not synced"),
            }
            let done = done.map_err(|why| {
                let ErrorBody { code, message, .. } = why.into();
                (code, message)
            });
            let _ = say.send(Some(done));
        });
    }

    pub(crate) async fn brought_to(
        &self,
        app: &App,
        machine: &str,
        source: &Source,
        commit: &str,
    ) -> Result<Option<Failure>, ApiError> {
        let machine = app.machines.find(machine)?;
        let Setup { remote, branch, .. } = &source.setup;
        // The timer can still get in between, but hardly twice.
        for _ in 0..2 {
            let found = setup::run_anew(&machine, &source.sync).await?;
            if let Some(failure) = found.record.waiting.or(found.record.commit) {
                return Ok(Some(failure));
            }
            let there = found.state.commit.map(|commit| commit.id);
            if let Some(there) = there {
                if there == commit {
                    return Ok(None);
                }
                // Somebody has pushed more since then.
                let (mirror, _turn) = self.turn(remote).await;
                if mirror.fetch(branch).await.is_ok() && mirror.includes(&there, commit).await {
                    return Ok(None);
                }
            }
        }
        let message = "it has synced, but doesn't have the new commit";
        Err(ApiError::new(ErrorCode::UnitFailed, message))
    }

    /// How [`Self::bring`] went. `None` if that isn't known.
    pub(crate) fn outcome(&self, machine: &str, commit: &str) -> Option<watch::Receiver<Brought>> {
        let brought = self.brought.lock();
        let brought = brought.unwrap_or_else(PoisonError::into_inner);
        brought
            .get(&(machine.to_string(), commit.to_string()))
            .cloned()
    }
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
