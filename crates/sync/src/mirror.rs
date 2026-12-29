//! Sooth's own copy of a repository. It has no files, only git's objects: a commit is
//! made from the changes alone, and nothing is ever merged. If it's deleted, the next
//! use fetches it anew.
//!
//! Git here is the user's own, with their name, their keys and their logins, unless
//! there is an [`Access`] just for this repository.

use std::collections::{BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use host::syncs::is_or_is_in;
use tokio::process::Command;

use crate::git::{Ended, GitError, ended, program, quoted, run};

type Result<T, E = MirrorError> = std::result::Result<T, E>;

const TIMEOUT: Duration = Duration::from_secs(30);
/// The first time everything comes.
const FETCH: Duration = Duration::from_secs(10 * 60);

/// How far back a history goes.
const COMMITS: &str = "--max-count=50";

/// Links that lead to links, before it's taken for a circle.
const LINKS: usize = 20;

#[derive(Debug, thiserror::Error)]
pub enum MirrorError {
    /// In git's own words.
    #[error(transparent)]
    Git(#[from] GitError),
    #[error("{0} leads out of the repository")]
    Outside(String),
    #[error("{0} isn't text")]
    NotText(String),
}

impl From<std::io::Error> for MirrorError {
    fn from(e: std::io::Error) -> Self {
        GitError::from(e).into()
    }
}

/// How to log in to this repository, if not as git does for the user. At most one is
/// used: a key for an address of ssh, a token for any other.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Access {
    pub key: Option<PathBuf>,
    pub token: Option<PathBuf>,
}

/// A file as it is in a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Where it really is: the path asked for can lead through links.
    pub path: String,
    /// `None` if there is no such file.
    pub text: Option<String>,
    mode: String,
}

/// A commit that changed a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub id: String,
    /// In seconds since 1970.
    pub time: u64,
    pub author: String,
    pub subject: String,
    /// The file before and after. `None` if there was none, or if it isn't text.
    pub before: Option<String>,
    pub after: Option<String>,
}

/// Who commits are made as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Author {
    pub name: String,
    pub email: String,
}

impl Author {
    /// Whether git would take it as it is. It leaves out what can't be in there.
    pub fn is_valid(&self) -> bool {
        let fits = |text: &str| {
            let odd = |c: char| c.is_control() || matches!(c, '<' | '>');
            !text.is_empty() && text.trim() == text && !text.contains(odd)
        };
        fits(&self.name) && fits(&self.email) && !self.email.contains(' ')
    }

    /// What git has for the user, or else what sooth takes.
    pub async fn of_git() -> Self {
        let ask = async |key: &str| {
            let mut cmd = program();
            cmd.args(["config", "--get", key]);
            let found = run(cmd, b"", TIMEOUT).await.ok().map(text);
            found.filter(|value| !value.is_empty())
        };
        Self {
            name: ask("user.name").await.unwrap_or_else(|| NAME.to_string()),
            email: ask("user.email").await.unwrap_or_else(|| EMAIL.to_string()),
        }
    }
}

const NAME: &str = "sooth";
const EMAIL: &str = "sooth@localhost";

#[derive(Debug, Clone)]
pub struct Mirror {
    folder: PathBuf,
    remote: String,
    access: Access,
    author: Option<Author>,
}

fn text(out: Vec<u8>) -> String {
    String::from_utf8_lossy(&out).trim_end().to_string()
}

fn tip(branch: &str) -> String {
    format!("refs/sooth/{branch}")
}

impl Mirror {
    pub fn new(folder: PathBuf, remote: &str, access: Access) -> Self {
        Self {
            folder,
            remote: remote.to_string(),
            access,
            author: None,
        }
    }

    /// Makes commits as someone else than git does for the user.
    pub fn by(self, author: Option<Author>) -> Self {
        Self { author, ..self }
    }

    fn command(&self) -> Command {
        let mut cmd = program();
        // Nobody is there to answer a question. Empty means not to ask at all.
        cmd.env("GIT_ASKPASS", "")
            .env_remove("SSH_ASKPASS")
            .env("GIT_SSH_COMMAND", self.ssh());
        if let Some(token) = &self.access.token {
            // The first one takes away what the user has.
            cmd.env("SOOTH_GIT_TOKEN", token)
                .args(["-c", "credential.helper="])
                .args(["-c", HELPER]);
        }
        cmd.arg("--git-dir").arg(&self.folder);
        cmd
    }

    /// As for a sync, the server's key is taken the first time, and has to stay the same.
    fn ssh(&self) -> String {
        let own = self.folder.with_extension("known_hosts");
        let known = format!("\"{}\" ~/.ssh/known_hosts", own.display());
        let mut ssh = format!(
            "ssh -o BatchMode=yes -o ConnectTimeout=20 -o ServerAliveInterval=15 \
             -o StrictHostKeyChecking=accept-new -o UserKnownHostsFile={}",
            quoted(&known)
        );
        if let Some(key) = &self.access.key {
            let key = quoted(&key.to_string_lossy());
            ssh.push_str(&format!(
                " -o IdentitiesOnly=yes -o IdentityAgent=none -i {key}"
            ));
        }
        ssh
    }

    async fn git(&self, args: &[&str]) -> Result<Vec<u8>> {
        self.git_with(args, b"").await
    }

    async fn git_with(&self, args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
        let mut cmd = self.command();
        cmd.args(args);
        Ok(run(cmd, input, TIMEOUT).await?)
    }

    /// The branch's newest commit, asked of the server.
    pub async fn fetch(&self, branch: &str) -> Result<String> {
        if !self.folder.join("HEAD").exists() {
            if let Some(folder) = self.folder.parent() {
                fs::create_dir_all(folder)?;
            }
            self.git(&["init", "--quiet", "--bare"]).await?;
        }
        let mut cmd = self.command();
        cmd.args(["-c", "http.lowSpeedLimit=1", "-c", "http.lowSpeedTime=60"])
            .args(["fetch", "--quiet", "--no-tags", "--", &self.remote])
            .arg(format!("+refs/heads/{branch}:{}", tip(branch)));
        run(cmd, b"", FETCH).await?;
        self.last(branch).await
    }

    /// The same as far as is known here, without asking anyone.
    pub async fn last(&self, branch: &str) -> Result<String> {
        let name = format!("{}^{{commit}}", tip(branch));
        Ok(text(self.git(&["rev-parse", "--verify", &name]).await?))
    }

    /// Fails if this commit couldn't be pushed. Some servers only find out when it's done.
    pub async fn try_push(&self, commit: &str, branch: &str) -> Result<()> {
        self.push_with(&["--dry-run"], commit, branch).await?;
        Ok(())
    }

    /// Gives the server a commit. False if somebody else was quicker: then it doesn't
    /// have it. Never forces anything.
    pub async fn push(&self, commit: &str, branch: &str) -> Result<bool> {
        if !self.push_with(&[], commit, branch).await? {
            return Ok(false);
        }
        self.git(&["update-ref", &tip(branch), commit]).await?;
        Ok(true)
    }

    async fn push_with(&self, how: &[&str], commit: &str, branch: &str) -> Result<bool> {
        let mut cmd = self.command();
        cmd.args(["push", "--porcelain", "--no-verify"])
            .args(how)
            .args(["--", &self.remote])
            .arg(format!("{commit}:refs/heads/{branch}"));
        let Ended {
            code,
            stdout,
            stderr,
        } = ended(cmd, b"", TIMEOUT).await?;
        if code == Some(0) {
            return Ok(true);
        }
        // `[remote rejected]` is the server's own decision, such as a protected branch.
        let refused = String::from_utf8_lossy(&stdout).contains("\t[rejected]");
        match refused {
            true => Ok(false),
            false => Err(GitError::Failed(stderr).into()),
        }
    }

    /// Whether everything in one commit is in the other one too. Not if either isn't here.
    pub async fn includes(&self, newer: &str, older: &str) -> bool {
        let asked = ["merge-base", "--is-ancestor", older, newer];
        self.git(&asked).await.is_ok()
    }

    /// The commits that are in one but not in the other.
    pub async fn missing(&self, newer: &str, older: &str) -> Result<Vec<String>> {
        let not = format!("^{older}");
        let out = self.git(&["rev-list", newer, &not, "--"]).await?;
        Ok(text(out).lines().map(str::to_string).collect())
    }

    /// Mode and id of what is at that path.
    async fn at(&self, commit: &str, path: &str) -> Result<Option<(String, String)>> {
        let out = self
            .git(&["ls-tree", "-z", "--full-tree", commit, "--", path])
            .await?;
        let line = String::from_utf8_lossy(&out).into_owned();
        let mut words = line.split(['\t', '\0']).next().unwrap_or("").split(' ');
        let (mode, _, id) = (words.next(), words.next(), words.next());
        Ok(mode.zip(id).map(|(m, i)| (m.to_string(), i.to_string())))
    }

    /// Where a path leads, with mode and id of what is there. Links on the way are
    /// followed, and so is the last one if it's about what is `behind` it.
    async fn follow(
        &self,
        commit: &str,
        path: &str,
        behind: bool,
    ) -> Result<(String, Option<(String, String)>)> {
        let outside = || MirrorError::Outside(path.to_string());
        let mut left: VecDeque<_> = path.split('/').map(str::to_string).collect();
        let mut place: Vec<String> = Vec::new();
        let mut found = None;
        let mut links = 0;
        while let Some(part) = left.pop_front() {
            match part.as_str() {
                "" | "." => continue,
                ".." => {
                    place.pop().ok_or_else(outside)?;
                    continue;
                }
                _ => place.push(part),
            }
            found = self.at(commit, &place.join("/")).await?;
            let is_link = found.as_ref().is_some_and(|(mode, _)| mode == "120000");
            if let Some((_, id)) = found.as_ref().filter(|_| is_link)
                && (behind || !left.is_empty())
            {
                let to = text(self.git(&["cat-file", "blob", id]).await?);
                links += 1;
                if to.starts_with('/') || links > LINKS {
                    return Err(outside());
                }
                place.pop();
                for part in to.split('/').rev() {
                    left.push_front(part.to_string());
                }
            }
        }
        Ok((place.join("/"), found))
    }

    /// The file at a path. The same goes for links as in [`Self::follow`].
    pub async fn entry(&self, commit: &str, path: &str, behind: bool) -> Result<Entry> {
        let (path, found) = self.follow(commit, path, behind).await?;
        let Some((mode, id)) = found.filter(|(mode, _)| mode != "040000") else {
            let mode = "100644".to_string();
            return Ok(Entry {
                path,
                text: None,
                mode,
            });
        };
        let bytes = self.git(&["cat-file", "blob", &id]).await?;
        let Ok(text) = String::from_utf8(bytes) else {
            return Err(MirrorError::NotText(path));
        };
        Ok(Entry {
            path,
            text: Some(text),
            mode,
        })
    }

    /// Whether a folder has any of these files, in itself or behind a link. All of the
    /// repository if it's empty.
    pub async fn uses(&self, commit: &str, folder: &str, files: &[String]) -> Result<bool> {
        let mut seen = BTreeSet::new();
        let mut left = vec![folder.to_string()];
        while let Some(next) = left.pop() {
            let place = match self.follow(commit, &next, true).await {
                Ok((place, _)) => place,
                // Whatever is there, it isn't one of the files.
                Err(MirrorError::Outside(_)) => continue,
                Err(why) => return Err(why),
            };
            if place.is_empty() || files.iter().any(|file| is_or_is_in(file, &place)) {
                return Ok(true);
            }
            if seen.insert(place.clone()) {
                left.extend(self.links(commit, &place).await?);
            }
        }
        Ok(false)
    }

    /// Where the links in a folder lead.
    async fn links(&self, commit: &str, folder: &str) -> Result<Vec<String>> {
        let out = self
            .git(&["ls-tree", "-r", "-z", "--full-tree", commit, "--", folder])
            .await?;
        let out = String::from_utf8_lossy(&out).into_owned();
        let mut links = Vec::new();
        for line in out.split('\0') {
            let Some((about, path)) = line.split_once('\t') else {
                continue;
            };
            let Some(id) = about.strip_prefix("120000 blob ") else {
                continue;
            };
            let to = text(self.git(&["cat-file", "blob", id]).await?);
            if !to.starts_with('/') {
                let (parent, _) = path.rsplit_once('/').unwrap_or_default();
                links.push(format!("{parent}/{to}"));
            }
        }
        Ok(links)
    }

    /// Makes a commit on top of another one. Each file gets this text, or goes. Without
    /// a difference it's the same commit. Nobody else has it before [`Self::push`].
    pub async fn commit(
        &self,
        parent: &str,
        files: &[(Entry, Option<String>)],
        message: &str,
    ) -> Result<String> {
        let scratch = tempfile::tempdir()?;
        let index = scratch.path().join("index");
        let with_index = |args: &[&str]| {
            let mut cmd = self.command();
            cmd.env("GIT_INDEX_FILE", &index).args(args);
            cmd
        };
        run(with_index(&["read-tree", parent]), b"", TIMEOUT).await?;
        let mut lines = String::new();
        for (entry, text) in files {
            let line = match text {
                Some(text) => {
                    let id = self.git_with(&["hash-object", "-w", "--stdin"], text.as_bytes());
                    let id = String::from_utf8_lossy(&id.await?).trim().to_string();
                    format!("{} {id}\t{}\0", entry.mode, entry.path)
                }
                None => format!("0 {}\t{}\0", "0".repeat(40), entry.path),
            };
            lines.push_str(&line);
        }
        let update = with_index(&["update-index", "-z", "--index-info"]);
        run(update, lines.as_bytes(), TIMEOUT).await?;
        let tree = text(run(with_index(&["write-tree"]), b"", TIMEOUT).await?);
        let old = format!("{parent}^{{tree}}");
        if text(self.git(&["rev-parse", &old]).await?) == tree {
            return Ok(parent.to_string());
        }
        let mut cmd = self.command();
        // Git would make them up, from the name of the machine.
        for (key, value, variables) in [
            ("user.name", NAME, ["GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME"]),
            (
                "user.email",
                EMAIL,
                ["GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"],
            ),
        ] {
            if self.git(&["config", "--get", key]).await.is_err() {
                for variable in variables {
                    if std::env::var_os(variable).is_none() {
                        cmd.env(variable, value);
                    }
                }
            }
        }
        if let Some(Author { name, email }) = &self.author {
            for (value, variables) in [
                (name, ["GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME"]),
                (email, ["GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"]),
            ] {
                for variable in variables {
                    cmd.env(variable, value);
                }
            }
        }
        cmd.args(["commit-tree", &tree, "-p", parent]);
        Ok(text(run(cmd, message.as_bytes(), TIMEOUT).await?))
    }

    /// The last commits that changed a file, newest first, also under an earlier name.
    pub async fn history(&self, commit: &str, path: &str) -> Result<Vec<Change>> {
        let out = self
            .git(&[
                "log",
                "--follow",
                "--raw",
                "--no-abbrev",
                COMMITS,
                "--format=%x01%H%x02%ct%x02%an%x02%s",
                commit,
                "--",
                path,
            ])
            .await?;
        let out = String::from_utf8_lossy(&out).into_owned();
        let mut found = Vec::new();
        for one in out.split('\x01').skip(1) {
            let mut lines = one.lines();
            let mut about = lines.next().unwrap_or_default().splitn(4, '\x02');
            let mut next = || about.next().unwrap_or_default().to_string();
            let (id, time, author, subject) = (next(), next(), next(), next());
            // `:100644 100644 <old id> <new id> M<tab>path`
            let mut ids = lines.find_map(|line| line.strip_prefix(':')).into_iter();
            let mut ids = ids.next().unwrap_or_default().split(' ').skip(2);
            found.push(Change {
                id,
                time: time.parse().unwrap_or_default(),
                author,
                subject,
                before: self.blob(ids.next()).await?,
                after: self.blob(ids.next()).await?,
            });
        }
        Ok(found)
    }

    async fn blob(&self, id: Option<&str>) -> Result<Option<String>> {
        match id.filter(|id| id.contains(|c| c != '0')) {
            Some(id) => Ok(String::from_utf8(self.git(&["cat-file", "blob", id]).await?).ok()),
            None => Ok(None),
        }
    }
}

/// Gives git the token from its file. So it's in no argument and no variable. Services
/// that take a token don't look at the name, but want one.
const HELPER: &str = "credential.helper=!f() { [ \"$1\" != get ] || \
    { echo username=sooth; printf 'password=%s\\n' \"$(cat -- \"$SOOTH_GIT_TOKEN\")\"; }; }; f";

/// Makes a key at that path. Its public half is next to it, with `.pub` at the end.
pub async fn make_key(at: &Path) -> Result<()> {
    let mut cmd = Command::new("ssh-keygen");
    cmd.args(["-q", "-t", "ed25519", "-N", "", "-C", "sooth", "-f"])
        .arg(at);
    run(cmd, b"", TIMEOUT).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Origin;

    async fn place(files: &[(&str, &str)]) -> (Origin, tempfile::TempDir, Mirror, String) {
        let origin = Origin::new();
        origin.commit(files);
        origin.checkout("elsewhere");
        let home = tempfile::tempdir().unwrap();
        let remote = origin.folder().to_string_lossy().into_owned();
        let mirror = Mirror::new(home.path().join("a/b.git"), &remote, Access::default());
        let tip = mirror.fetch("main").await.unwrap();
        (origin, home, mirror, tip)
    }

    async fn change(mirror: &Mirror, tip: &str, path: &str, text: Option<&str>) -> String {
        let entry = mirror.entry(tip, path, text.is_some()).await.unwrap();
        let files = [(entry, text.map(str::to_string))];
        mirror.commit(tip, &files, "a change\n").await.unwrap()
    }

    #[tokio::test]
    async fn commits_and_pushes() {
        let files = [("nas/web.container", "1"), ("other", "x")];
        let (origin, _home, mirror, first) = place(&files).await;
        mirror.try_push(&first, "main").await.unwrap();
        let second = change(&mirror, &first, "nas/web.container", Some("2")).await;
        assert!(mirror.push(&second, "main").await.unwrap());
        assert_eq!(mirror.last("main").await.unwrap(), second);
        assert_eq!(origin.show("main:nas/web.container"), "2");
        assert_eq!(origin.show("main:other"), "x");
        assert!(mirror.includes(&second, &first).await);
        assert!(!mirror.includes(&first, &second).await);
        // Nothing to change.
        let same = change(&mirror, &second, "nas/web.container", Some("2")).await;
        assert_eq!(same, second);

        // Somebody else is quicker.
        let third = change(&mirror, &first, "other", None).await;
        assert!(!mirror.push(&third, "main").await.unwrap());
        assert_eq!(origin.show("main:nas/web.container"), "2");
        let gone = change(&mirror, &second, "other", None).await;
        assert!(mirror.push(&gone, "main").await.unwrap());
        assert!(
            mirror
                .entry(&gone, "other", true)
                .await
                .unwrap()
                .text
                .is_none()
        );
    }

    #[tokio::test]
    async fn a_history() {
        let (_origin, _home, mirror, first) = place(&[("a.container", "1\n2\n3\n4\n")]).await;
        let second = change(&mirror, &first, "a.container", Some("1\n2\n3\n5\n")).await;
        let old = mirror.entry(&second, "a.container", false).await.unwrap();
        let new = mirror.entry(&second, "b/a.container", false).await.unwrap();
        let files = [(old, None), (new, Some("1\n2\n3\n5\n".to_string()))];
        let moved = mirror.commit(&second, &files, "moved").await.unwrap();
        let history = mirror.history(&moved, "b/a.container").await.unwrap();
        let subjects: Vec<_> = history.iter().map(|c| &*c.subject).collect();
        assert_eq!(subjects, ["moved", "a change", "x"]);
        let texts = |i: usize| (history[i].before.as_deref(), history[i].after.as_deref());
        assert_eq!(texts(1), (Some("1\n2\n3\n4\n"), Some("1\n2\n3\n5\n")));
        assert_eq!(texts(2), (None, Some("1\n2\n3\n4\n")));
        assert_eq!(history[2].author, "t");
        assert!(mirror.history(&moved, "none").await.unwrap().is_empty());

        let me = Author {
            name: "Me Myself".to_string(),
            email: "me@home".to_string(),
        };
        let mirror = mirror.by(Some(me.clone()));
        let mine = change(&mirror, &moved, "b/a.container", None).await;
        let last = mirror.history(&mine, "b/a.container").await.unwrap();
        assert_eq!(last[0].author, "Me Myself");
        assert!(me.is_valid());
        for (name, email) in [
            ("", "a@b"),
            ("a", ""),
            ("a<b", "a@b"),
            ("a", "a b"),
            ("a\n", "b"),
        ] {
            let odd = Author {
                name: name.to_string(),
                email: email.to_string(),
            };
            assert!(!odd.is_valid(), "{odd:?}");
        }
    }

    #[tokio::test]
    async fn links_are_followed_inside() {
        let (origin, _home, mirror, _) = place(&[("shared/db.container", "1")]).await;
        origin.link("../shared", "nas");
        origin.link("db.container", "shared/also.container");
        origin.link("/etc", "etc");
        origin.link("../..", "up");
        origin.link("round", "round");
        let tip = Origin::commit_all(&origin.folder());
        assert_eq!(mirror.fetch("main").await.unwrap(), tip);
        assert!(mirror.fetch("no-such").await.is_err());
        // `nas` is at the top, so its `..` leads out.
        for path in ["nas/db.container", "etc/passwd", "up/x", "round/x"] {
            let found = mirror.entry(&tip, path, true).await;
            assert!(matches!(found, Err(MirrorError::Outside(_))), "{path}");
        }
        let behind = mirror.entry(&tip, "shared/also.container", true).await;
        assert_eq!(behind.unwrap().path, "shared/db.container");
        let link = mirror.entry(&tip, "shared/also.container", false).await;
        assert_eq!(link.unwrap().text.as_deref(), Some("db.container"));
    }

    #[tokio::test]
    async fn who_uses_a_file() {
        let files = [
            ("shared/db.container", "1"),
            ("shared/web/web.container", "1"),
            ("machines/nas/own.container", "1"),
            ("machines/nas2/own.container", "1"),
            ("machines/round/own.container", "1"),
        ];
        let (origin, _home, mirror, _) = place(&files).await;
        origin.link("../../shared/web", "machines/nas/web");
        origin.link("../nas/web/web.container", "machines/nas2/also.container");
        origin.link("../round", "machines/round/round");
        origin.link("/shared", "machines/round/shared");
        origin.link("machines/nas2", "box");
        let tip = Origin::commit_all(&origin.folder());
        mirror.fetch("main").await.unwrap();
        let who = async |file: &str| {
            let mut users = Vec::new();
            let file = [file.to_string()];
            for folder in ["", "machines/nas", "machines/nas2", "machines/round", "box"] {
                let uses = mirror.uses(&tip, folder, &file);
                if uses.await.unwrap() {
                    users.push(folder);
                }
            }
            users
        };
        assert_eq!(who("shared/db.container").await, [""]);
        let all = ["", "machines/nas", "machines/nas2", "box"];
        assert_eq!(who("shared/web/web.container").await, all);
        assert_eq!(
            who("machines/nas/own.container").await,
            ["", "machines/nas"]
        );
        // One that is to be new there.
        assert_eq!(who("shared/web/new.container").await, ["", "machines/nas"]);
        let new = ["other/x.container".to_string()];
        assert!(mirror.uses(&tip, "other", &new).await.unwrap());
    }

    #[test]
    fn a_token_comes_from_its_file() {
        let folder = tempfile::tempdir().unwrap();
        let token = folder.path().join("my token");
        fs::write(&token, "se$cret`x\n").unwrap();
        let helper = HELPER.strip_prefix("credential.helper=!").unwrap();
        let said = |what: &str| {
            let out = std::process::Command::new("sh")
                .args(["-c", &format!("{helper} {what}")])
                .env("SOOTH_GIT_TOKEN", &token)
                .output()
                .unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        assert_eq!(said("get"), "username=sooth\npassword=se$cret`x\n");
        assert_eq!(said("store"), "");
    }
}
