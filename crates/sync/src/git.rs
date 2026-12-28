//! The checkout, through the `git` program.
//!
//! What was put in place last is remembered as `refs/sooth/applied`, and what
//! the server has as `refs/sooth/remote`. So a branch that was rewritten on the
//! server can be told from commits that somebody made here.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tempfile::NamedTempFile;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use crate::record::Commit;
use crate::settings::Settings;

pub(crate) const APPLIED: &str = "refs/sooth/applied";
pub(crate) const REMOTE: &str = "refs/sooth/remote";

/// Nothing here takes long except fetching.
const TIMEOUT: Duration = Duration::from_secs(60);
const FETCH: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, thiserror::Error)]
pub enum GitError {
    /// Its own words.
    #[error("{0}")]
    Failed(String),
    #[error("git took longer than {} s", .0.as_secs())]
    Timeout(Duration),
    #[error("can't run git: {0}")]
    Spawn(#[from] std::io::Error),
}

type Result<T, E = GitError> = std::result::Result<T, E>;

pub(crate) struct Ended {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: String,
}

/// Git, without a question to anyone and without whatever it's told to run.
pub(crate) fn program() -> Command {
    let mut cmd = Command::new("git");
    cmd.env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C.UTF-8")
        .args(["-c", "core.hooksPath=/dev/null"])
        .arg("--literal-pathspecs")
        // In the background it would end with this program, half done.
        .args(["-c", "gc.autoDetach=false"])
        .args(["-c", "maintenance.autoDetach=false"]);
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        cmd.env_remove(name);
    }
    cmd
}

pub(crate) async fn ended(mut cmd: Command, input: &[u8], after: Duration) -> Result<Ended> {
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let work = async {
        let mut child = cmd.spawn()?;
        let mut stdin = child.stdin.take();
        let write = async {
            if let Some(stdin) = &mut stdin {
                // It may end without reading all of it. Then its answer says why.
                let _ = stdin.write_all(input).await;
            }
            drop(stdin);
        };
        let ((), out) = tokio::join!(write, child.wait_with_output());
        out
    };
    let out = tokio::time::timeout(after, work).await;
    let out = out.map_err(|_| GitError::Timeout(after))??;
    Ok(Ended {
        code: out.status.code(),
        stdout: out.stdout,
        stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
    })
}

pub(crate) async fn run(cmd: Command, input: &[u8], after: Duration) -> Result<Vec<u8>> {
    let ended = ended(cmd, input, after).await?;
    match ended.code {
        Some(0) => Ok(ended.stdout),
        _ if ended.stderr.is_empty() => {
            Err(GitError::Failed("git failed without a word".to_string()))
        }
        _ => Err(GitError::Failed(ended.stderr)),
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Repo {
    pub(crate) folder: PathBuf,
    settings: Settings,
}

/// A copy of a key that nobody else can read, in memory. Podman makes secrets readable
/// for everyone, and `ssh` doesn't take a key like that if the file is the user's own.
fn only_ours(key: &Path) -> std::io::Result<NamedTempFile> {
    let mut text = fs::read(key)?;
    // Without it `ssh` says that it's no key at all.
    if text.last() != Some(&b'\n') {
        text.push(b'\n');
    }
    let memory = Path::new("/dev/shm");
    let mut copy = match memory.is_dir() {
        true => NamedTempFile::new_in(memory)?,
        false => NamedTempFile::new()?,
    };
    copy.write_all(&text)?;
    Ok(copy)
}

impl Repo {
    pub(crate) fn new(settings: &Settings) -> Self {
        Self {
            folder: settings.own_state().join("repo"),
            settings: settings.clone(),
        }
    }

    fn command(&self) -> Command {
        let mut cmd = program();
        // Nothing but what is said here, whoever's machine it is.
        cmd.env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args(["-c", "user.name=sooth", "-c", "user.email=sooth@localhost"]);
        cmd
    }

    async fn git(&self, args: &[&str]) -> Result<Vec<u8>> {
        let mut cmd = self.command();
        cmd.arg("-C").arg(&self.folder).args(args);
        run(cmd, b"", TIMEOUT).await
    }

    /// The paths in an answer to a command with `-z`.
    async fn paths(&self, args: &[&str]) -> Result<Vec<String>> {
        let out = self.git(args).await?;
        let paths = out.split(|b| *b == 0).filter(|path| !path.is_empty());
        Ok(paths
            .map(|path| String::from_utf8_lossy(path).into_owned())
            .collect())
    }

    /// Makes an empty repository if there is none.
    pub(crate) async fn prepare(&self) -> Result<()> {
        if !self.folder.join(".git/HEAD").exists() {
            fs::create_dir_all(&self.folder)?;
            let branch = format!("--initial-branch={}", self.settings.branch);
            self.git(&["init", "--quiet", &branch]).await?;
        }
        // Left if a run was ended in the middle. Only one runs at a time.
        let _ = fs::remove_file(self.folder.join(".git/index.lock"));
        self.git(&["config", "remote.origin.url", &self.settings.remote])
            .await?;
        Ok(())
    }

    /// Takes all files of the repository out, as before the first commit was put
    /// in place. Others stay.
    pub(crate) async fn take_out(&self) -> Result<()> {
        self.git(&[
            "rm",
            "-r",
            "--force",
            "--quiet",
            "--ignore-unmatch",
            "--",
            ".",
        ])
        .await?;
        for name in ["HEAD", APPLIED] {
            self.git(&["update-ref", "-d", name]).await?;
        }
        Ok(())
    }

    /// Asks the server for the branch, and gives its commit.
    pub(crate) async fn fetch(&self) -> Result<String> {
        let mut cmd = self.command();
        let from = format!("+refs/heads/{}:{REMOTE}", self.settings.branch);
        if let Some(token) = self.settings.token() {
            cmd.env("GIT_ASKPASS", std::env::current_exe()?)
                .env("SOOTH_SYNC_ASKED", token);
        }
        // It's gone as soon as git has ended.
        let key = self.settings.key().map(|key| only_ours(&key)).transpose()?;
        let key = key.as_ref().map(NamedTempFile::path);
        cmd.env("GIT_SSH_COMMAND", self.ssh(key))
            // A connection that has gone quiet.
            .args(["-c", "http.lowSpeedLimit=1", "-c", "http.lowSpeedTime=60"])
            .arg("-C")
            .arg(&self.folder)
            .args(["fetch", "--quiet", "--no-tags", "origin", &from]);
        run(cmd, b"", FETCH).await?;
        let commit = self.commit(REMOTE).await?;
        commit.ok_or_else(|| GitError::Failed("git fetched nothing".to_string()))
    }

    /// The server's key is taken the first time, and has to stay the same.
    fn ssh(&self, key: Option<&Path>) -> String {
        let known = self.settings.own_state().join("known_hosts");
        let mut ssh = format!(
            "ssh -F /dev/null -o BatchMode=yes -o ConnectTimeout=20 \
             -o ServerAliveInterval=15 -o StrictHostKeyChecking=accept-new \
             -o UserKnownHostsFile={}",
            quoted(&format!("\"{}\"", known.display()))
        );
        if let Some(key) = key {
            let key = quoted(&key.to_string_lossy());
            ssh.push_str(&format!(" -o IdentitiesOnly=yes -i {key}"));
        }
        ssh
    }

    /// The commit a name stands for, if there is any.
    pub(crate) async fn commit(&self, name: &str) -> Result<Option<String>> {
        let mut cmd = self.command();
        let name = format!("{name}^{{commit}}");
        cmd.arg("-C").arg(&self.folder);
        cmd.args(["rev-parse", "--verify", "--quiet", &name]);
        let ended = ended(cmd, b"", TIMEOUT).await?;
        match ended.code {
            Some(0) => Ok(Some(
                String::from_utf8_lossy(&ended.stdout).trim().to_string(),
            )),
            Some(1) => Ok(None),
            _ => Err(GitError::Failed(ended.stderr)),
        }
    }

    /// What people want to know of the commit whose files are there.
    pub(crate) async fn head(&self) -> Result<Option<Commit>> {
        if self.commit("HEAD").await?.is_none() {
            return Ok(None);
        }
        let about = self.git(&["log", "-1", "--format=%H%n%ct%n%s", "HEAD", "--"]);
        let about = String::from_utf8_lossy(&about.await?).into_owned();
        let mut lines = about.lines();
        let mut next = || lines.next().unwrap_or_default().to_string();
        Ok(Some(Commit {
            id: next(),
            time: next().parse().unwrap_or_default(),
            subject: next(),
        }))
    }

    /// Whether everything in one commit is in the other one too.
    pub(crate) async fn includes(&self, newer: &str, older: &str) -> Result<bool> {
        let mut cmd = self.command();
        cmd.arg("-C").arg(&self.folder);
        cmd.args(["merge-base", "--is-ancestor", older, newer]);
        let ended = ended(cmd, b"", TIMEOUT).await?;
        match ended.code {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(GitError::Failed(ended.stderr)),
        }
    }

    /// The files that aren't as they were committed. Those git doesn't know don't
    /// count: a container may keep its data there.
    pub(crate) async fn edited(&self) -> Result<Vec<String>> {
        self.paths(&["diff", "--name-only", "-z", "HEAD", "--"])
            .await
    }

    /// Those of these files that aren't as in the commit.
    pub(crate) async fn differing(&self, commit: &str, files: &[String]) -> Result<Vec<String>> {
        let mut args = vec!["diff", "--name-only", "--no-renames", "-z", commit, "--"];
        args.extend(files.iter().map(String::as_str));
        self.paths(&args).await
    }

    /// The files that git doesn't know, but the commit has.
    pub(crate) async fn in_the_way(&self, commit: &str) -> Result<Vec<String>> {
        let new = self.files(commit).await?;
        let mut unknown = self.paths(&["ls-files", "--others", "-z"]).await?;
        // `data/x` is in the way of a file called `data`, too.
        unknown.retain(|path| {
            new.iter()
                .any(|file| is_or_is_in(file, path) || is_or_is_in(path, file))
        });
        Ok(unknown)
    }

    /// All files of a commit.
    pub(crate) async fn files(&self, commit: &str) -> Result<Vec<String>> {
        self.paths(&["ls-tree", "-r", "--name-only", "-z", commit])
            .await
    }

    /// The files that differ, those that are new or gone included.
    pub(crate) async fn changed(&self, from: &str, to: &str) -> Result<Vec<String>> {
        self.paths(&["diff", "--name-only", "--no-renames", "-z", from, to, "--"])
            .await
    }

    /// Puts a copy of a commit into a folder of its own.
    pub(crate) async fn copy(&self, commit: &str, to: &Path) -> Result<()> {
        self.remove_copy(to).await?;
        let to = to.to_string_lossy();
        self.git(&["worktree", "add", "--quiet", "--detach", &to, commit])
            .await?;
        Ok(())
    }

    pub(crate) async fn remove_copy(&self, at: &Path) -> Result<()> {
        match fs::remove_dir_all(at) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        self.git(&["worktree", "prune"]).await?;
        Ok(())
    }

    /// Changes the files to those of a commit. It refuses if that would overwrite
    /// something, unless edits are to go to git's stash. That is also for when the last
    /// attempt was ended in the middle: what is there can be half of it.
    pub(crate) async fn put(&self, commit: &str, stash: bool) -> Result<()> {
        if stash && self.commit("HEAD").await?.is_some() && !self.edited().await?.is_empty() {
            self.git(&["stash", "push", "--quiet", "-m", "found by sooth-sync"])
                .await?;
        }
        let mut args = vec!["checkout", "--quiet", "--no-track"];
        if stash {
            args.push("--force");
        }
        args.extend(["-B", &self.settings.branch, commit, "--"]);
        self.git(&args).await?;
        self.git(&["update-ref", APPLIED, commit]).await?;
        Ok(())
    }
}

/// Whether a path is this one, or inside of it.
pub(crate) fn is_or_is_in(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

pub(crate) fn quoted(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Origin, settings};

    async fn repo(home: &Path, origin: &Origin) -> Repo {
        let repo = Repo::new(&settings(home, origin, ""));
        repo.prepare().await.unwrap();
        repo
    }

    #[test]
    fn a_key_that_others_could_read() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        let key = home.path().join("git-key");
        fs::write(&key, "a key").unwrap();
        fs::set_permissions(&key, fs::Permissions::from_mode(0o444)).unwrap();
        let copy = only_ours(&key).unwrap();
        let path = copy.path().to_path_buf();
        assert_eq!(fs::read_to_string(&path).unwrap(), "a key\n");
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        drop(copy);
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn fetches_and_puts() {
        let home = tempfile::tempdir().unwrap();
        let origin = Origin::new();
        let first = origin.commit(&[("a.container", "1"), ("b c/ä.env", "1")]);
        let repo = repo(home.path(), &origin).await;
        assert_eq!(repo.commit("HEAD").await.unwrap(), None);
        assert_eq!(repo.fetch().await.unwrap(), first);
        assert_eq!(
            repo.files(&first).await.unwrap(),
            ["a.container", "b c/ä.env"]
        );
        repo.put(&first, false).await.unwrap();
        assert_eq!(repo.commit("HEAD").await.unwrap(), Some(first.clone()));
        assert_eq!(repo.commit(APPLIED).await.unwrap(), Some(first.clone()));

        let second = origin.commit(&[("a.container", "2"), ("b c/ä.env", "")]);
        repo.prepare().await.unwrap();
        assert_eq!(repo.fetch().await.unwrap(), second);
        assert!(repo.includes(&second, &first).await.unwrap());
        assert!(!repo.includes(&first, &second).await.unwrap());
        let changed = repo.changed(&first, &second).await.unwrap();
        assert_eq!(changed, ["a.container", "b c/ä.env"]);
        // Nothing has changed yet.
        assert_eq!(repo.edited().await.unwrap(), [""; 0]);
        let copy = home.path().join("copy");
        repo.copy(&second, &copy).await.unwrap();
        repo.copy(&second, &copy).await.unwrap();
        assert_eq!(fs::read_to_string(copy.join("a.container")).unwrap(), "2");
        repo.remove_copy(&copy).await.unwrap();
        assert!(!copy.exists());
    }

    #[tokio::test]
    async fn keeps_what_was_edited_here() {
        let home = tempfile::tempdir().unwrap();
        let origin = Origin::new();
        let first = origin.commit(&[("a", "1"), ("b", "1")]);
        let second = origin.commit(&[("a", "2"), ("new/x", "2")]);
        let repo = repo(home.path(), &origin).await;
        repo.fetch().await.unwrap();
        repo.put(&first, false).await.unwrap();
        let write = |name: &str, text: &str| {
            let path = repo.folder.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write("a", "mine");
        write("other", "data");
        assert_eq!(repo.edited().await.unwrap(), ["a"]);
        assert_eq!(repo.in_the_way(&second).await.unwrap(), [""; 0]);
        write("new", "mine");
        assert_eq!(repo.in_the_way(&second).await.unwrap(), ["new"]);
        repo.put(&second, false).await.unwrap_err();

        // As if a run had been ended in the middle.
        repo.put(&second, true).await.unwrap();
        assert_eq!(fs::read_to_string(repo.folder.join("a")).unwrap(), "2");
        let stash = repo.git(&["stash", "show", "-p"]).await.unwrap();
        assert!(String::from_utf8(stash).unwrap().contains("+mine"));
        assert!(repo.folder.join("other").exists());
    }

    #[tokio::test]
    async fn says_what_git_says() {
        let home = tempfile::tempdir().unwrap();
        let origin = Origin::new();
        let repo = repo(home.path(), &origin).await;
        let error = repo.fetch().await.unwrap_err().to_string();
        assert!(error.contains("couldn't find remote ref"), "{error}");
    }
}
