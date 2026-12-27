//! The key by which a machine is recognised: seeing it, and trusting it.
//!
//! `ssh` does all of it, so that aliases, ports and jump hosts from
//! `~/.ssh/config` count here too. `ssh-keyscan` knows nothing of those.

use std::fs::{DirBuilder, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

use crate::{Error, Result, SshHost, SshProblem};

const WHAT: &str = "asking for the machine's key";

/// More than `ssh` takes to give up by itself, also with a jump host.
const TIMEOUT: Duration = Duration::from_secs(30);

/// For every call here. No connection is shared: an open one asks for no key.
const OPTIONS: &[&str] = &[
    "BatchMode=yes",
    "ConnectTimeout=10",
    "ControlPath=none",
    "LogLevel=ERROR",
    // The key comes before the login, which isn't needed then.
    "PreferredAuthentications=none",
    "RemoteCommand=none",
    "PermitLocalCommand=no",
    "ClearAllForwardings=yes",
];

/// The key a machine shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostKey {
    /// Such as `ED25519`.
    pub kind: String,
    /// What to compare, in the form `ssh` shows it: `SHA256:…`.
    pub fingerprint: String,
    /// What `known_hosts` needs to have about it.
    lines: String,
}

impl HostKey {
    /// Asks a machine for it. This trusts nothing, and doesn't log in.
    pub async fn of(host: &SshHost) -> Result<Self> {
        let folder = Scratch::new().map_err(cannot_save)?;
        let file = folder.0.join("known_hosts");
        let mut known = std::ffi::OsString::from("UserKnownHostsFile=");
        known.push(&file);
        let mut ssh = ssh();
        // It goes into a file of ours only, as the first one of a new machine.
        ssh.args(["-o", "StrictHostKeyChecking=accept-new"])
            .args(["-o", "GlobalKnownHostsFile=/dev/null", "-o"])
            .arg(known)
            .args(["--", host.as_str(), "true"]);
        let said = run(ssh).await?;
        let lines = match std::fs::read_to_string(&file) {
            Ok(lines) if !lines.trim().is_empty() => lines,
            // It didn't get that far.
            _ => return Err(no_key(&said.stderr)),
        };
        let mut keygen = Command::new("ssh-keygen");
        keygen.arg("-l").arg("-f").arg(&file);
        let said = run(keygen).await?;
        let (kind, fingerprint) = read(&said.stdout).ok_or_else(|| Error::Unexpected {
            what: "ssh-keygen".to_string(),
            detail: format!("{} {}", said.stdout.trim(), said.stderr.trim()),
        })?;
        Ok(Self {
            kind,
            fingerprint,
            lines,
        })
    }

    /// Adds the key to the user's `known_hosts`, if it's still the one with this
    /// `fingerprint`. Never in place of another one: that is refused with
    /// [`SshProblem::ChangedKey`], and for the user to remove.
    pub async fn trust(host: &SshHost, fingerprint: &str) -> Result<()> {
        let mut ssh = ssh();
        ssh.args(["-o", "StrictHostKeyChecking=yes"])
            .args(["--", host.as_str(), "true"]);
        let said = run(ssh).await?;
        match SshProblem::from_stderr(&said.stderr) {
            SshProblem::UnknownKey(_) => {}
            // It gets as far as the login, so it's known already. Some let
            // everyone in.
            _ if said.success => return Ok(()),
            SshProblem::Refused(_) => return Ok(()),
            other => return Err(Error::Ssh(other)),
        }
        let key = Self::of(host).await?;
        if key.fingerprint != fingerprint {
            return Err(Error::Unexpected {
                what: "the machine".to_string(),
                detail: format!("its key is another one now, {}", key.fingerprint),
            });
        }
        let mut config = Command::new("ssh");
        config.args(["-T", "-G", "--", host.as_str()]);
        let file = known_hosts(&run(config).await?.stdout)?;
        append(&file, &key.lines).map_err(|source| Error::Failed {
            what: format!("adding the key to {}", file.display()),
            code: 1,
            message: source.to_string(),
        })
    }
}

fn ssh() -> Command {
    let mut ssh = Command::new("ssh");
    ssh.arg("-T");
    for option in OPTIONS {
        ssh.args(["-o", option]);
    }
    ssh
}

struct Said {
    success: bool,
    stdout: String,
    stderr: String,
}

async fn run(mut command: Command) -> Result<Said> {
    let program = match command.as_std().get_program().to_str() {
        Some("ssh-keygen") => "ssh-keygen",
        _ => "ssh",
    };
    let output = command.stdin(Stdio::null()).kill_on_drop(true).output();
    let timeout = |_| Error::Timeout {
        what: WHAT.to_string(),
        after: TIMEOUT,
    };
    let output = tokio::time::timeout(TIMEOUT, output)
        .await
        .map_err(timeout)?
        .map_err(|source| Error::Spawn { program, source })?;
    Ok(Said {
        success: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

fn no_key(stderr: &str) -> Error {
    match SshProblem::from_stderr(stderr) {
        // Not the machine's own, which can't be unknown here: a jump host's.
        SshProblem::UnknownKey(text) | SshProblem::ChangedKey(text) => Error::Failed {
            what: WHAT.to_string(),
            code: 255,
            message: text,
        },
        other => Error::Ssh(other),
    }
}

fn cannot_save(source: std::io::Error) -> Error {
    Error::Failed {
        what: WHAT.to_string(),
        code: 1,
        message: source.to_string(),
    }
}

/// The kind and the fingerprint in what `ssh-keygen -l` prints, as in
/// `256 SHA256:rgCI… nas (ED25519)`.
fn read(listing: &str) -> Option<(String, String)> {
    let line = listing.lines().next()?;
    let fingerprint = line.split_whitespace().nth(1)?;
    let kind = line.trim_end().strip_suffix(')')?.rsplit_once('(')?.1;
    fingerprint
        .starts_with("SHA256:")
        .then(|| (kind.to_string(), fingerprint.to_string()))
}

/// Where `ssh` itself would add a key, from what `ssh -G` prints.
fn known_hosts(config: &str) -> Result<PathBuf> {
    let files = config
        .lines()
        .find_map(|line| line.strip_prefix("userknownhostsfile "));
    let first = files.and_then(|files| files.split_whitespace().next());
    match first {
        // ssh would still fill something in for a `%`.
        Some(path) if path.starts_with('/') && !path.contains('%') => Ok(path.into()),
        other => Err(Error::Failed {
            what: "adding the key".to_string(),
            code: 1,
            message: format!(
                "UserKnownHostsFile in ~/.ssh/config is {}, which sooth can't write to",
                other.unwrap_or("none")
            ),
        }),
    }
}

fn append(file: &Path, lines: &str) -> std::io::Result<()> {
    if let Some(folder) = file.parent() {
        match DirBuilder::new().mode(0o700).create(folder) {
            Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
    }
    let mut known = OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .mode(0o600)
        .open(file)?;
    let mut old = Vec::new();
    known.read_to_end(&mut old)?;
    let gap = if old.is_empty() || old.ends_with(b"\n") {
        ""
    } else {
        "\n"
    };
    // At once, as others may add to it too.
    known.write_all(format!("{gap}{}\n", lines.trim_end()).as_bytes())?;
    known.sync_all()
}

/// A folder only this user can open, gone when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> std::io::Result<Self> {
        let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        let base = base.unwrap_or_else(std::env::temp_dir);
        for n in 0..1000 {
            let folder = base.join(format!("sooth-key-{}-{n}", std::process::id()));
            match DirBuilder::new().mode(0o700).create(&folder) {
                Ok(()) => return Ok(Self(folder)),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        Err(ErrorKind::AlreadyExists.into())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn fingerprints() {
        let named = "256 SHA256:rgCIfYu0j3I nas (ED25519)\n";
        let expected = Some(("ED25519".to_string(), "SHA256:rgCIfYu0j3I".to_string()));
        assert_eq!(read(named), expected);
        // Debian keeps no names in there.
        assert_eq!(
            read("256 SHA256:rgCIfYu0j3I |1|a/b=|c= (ED25519)"),
            expected
        );
        assert_eq!(read(""), None);
        assert_eq!(read("k is not a public key file."), None);
    }

    #[test]
    fn where_ssh_keeps_keys() {
        let config = |files: &str| format!("user me\nuserknownhostsfile {files}\nport 22\n");
        let usual = known_hosts(&config(
            "/home/me/.ssh/known_hosts /home/me/.ssh/known_hosts2",
        ));
        assert_eq!(usual.unwrap(), Path::new("/home/me/.ssh/known_hosts"));
        for odd in ["none", "/home/me/.ssh/known_%h", ""] {
            assert!(known_hosts(&config(odd)).is_err(), "{odd}");
        }
    }

    #[test]
    fn a_key_is_added_and_nothing_lost() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join(".ssh/known_hosts");
        append(&file, "a key\n").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "a key\n");
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&file), mode(file.parent().unwrap())), (0o600, 0o700));

        std::fs::write(&file, "a key\nwithout an end").unwrap();
        append(&file, "b key").unwrap();
        let all = std::fs::read_to_string(&file).unwrap();
        assert_eq!(all, "a key\nwithout an end\nb key\n");
    }

    #[test]
    fn a_jump_hosts_key_isnt_taken_for_the_machines() {
        let error = no_key("Host key verification failed.\n");
        assert!(matches!(error, Error::Failed { .. }), "{error:?}");
        let error = no_key("ssh: connect to host nas port 22: Connection refused\n");
        assert!(matches!(error, Error::Ssh(SshProblem::Unreachable(_))));
    }
}
