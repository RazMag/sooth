//! How `ssh` is called.

use std::fmt;
use std::fs::DirBuilder;
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::process::Stdio;

use tokio::process::Command;

use crate::{Error, Result};

/// Where to connect, in the form `ssh` takes: a name from `~/.ssh/config`,
/// `user@host` or `ssh://user@host:port`. Ports, keys and jump hosts belong in
/// `~/.ssh/config`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SshHost(String);

impl SshHost {
    /// `None` for something `ssh` could take for an option, or that isn't one
    /// word, or that means something to the shell a `ProxyCommand` runs in.
    pub fn parse(host: &str) -> Option<Self> {
        let odd = |c: char| c.is_whitespace() || c.is_control() || "'`\"$;&<>|(){}".contains(c);
        (!host.is_empty() && !host.starts_with('-') && !host.contains(odd))
            .then(|| Self(host.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SshHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Options for every call. The rest comes from `~/.ssh/config`.
const OPTIONS: &[&str] = &[
    // Nobody is there to answer a question.
    "BatchMode=yes",
    // A new key is for the user to accept, not for us.
    "StrictHostKeyChecking=yes",
    "ConnectTimeout=10",
    // Notices a silent connection after 15 s.
    "ServerAliveInterval=5",
    "ServerAliveCountMax=2",
    // Later calls reuse the first one's connection: 0.2 s instead of 1 s.
    "ControlMaster=auto",
    "ControlPersist=60",
    // Leaves banners out of the error messages.
    "LogLevel=ERROR",
    // Things a config may ask for that make no sense here.
    "RemoteCommand=none",
    "RequestTTY=no",
    "PermitLocalCommand=no",
    "ForwardAgent=no",
    "ForwardX11=no",
    "ClearAllForwardings=yes",
];

#[derive(Debug)]
pub struct Ssh {
    host: SshHost,
    /// Where the shared connections' sockets are. Only this user can open it.
    sockets: PathBuf,
}

impl Ssh {
    pub(crate) fn new(host: SshHost) -> Result<Self> {
        let spawn = |source| Error::Spawn {
            program: "ssh",
            source,
        };
        let base = std::env::var_os("XDG_RUNTIME_DIR")
            .ok_or_else(|| spawn(std::io::Error::other("XDG_RUNTIME_DIR is not set")))?;
        let sockets = PathBuf::from(base).join("sooth-ssh");
        match DirBuilder::new().mode(0o700).create(&sockets) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(spawn(e)),
            _ => Ok(Self { host, sockets }),
        }
    }

    /// `ssh … host 'remote'`. `remote` is always one of our constants.
    pub(crate) fn command(&self, remote: &'static str) -> Command {
        let mut cmd = self.base();
        cmd.arg("--").arg(&self.host.0).arg(remote);
        cmd
    }

    /// Ends the shared connection, which would otherwise linger for a minute.
    pub(crate) async fn close(&self) {
        let mut cmd = self.base();
        cmd.args(["-O", "exit", "--", &self.host.0]);
        let quiet = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // Fails if there is no shared connection, which is just as good.
        let _ = quiet.status().await;
    }

    fn base(&self) -> Command {
        let mut cmd = Command::new("ssh");
        cmd.arg("-T");
        for option in OPTIONS {
            cmd.args(["-o", option]);
        }
        let mut path = std::ffi::OsString::from("ControlPath=");
        path.push(self.sockets.join("%C"));
        cmd.arg("-o").arg(path);
        cmd
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_cannot_be_options() {
        for ok in ["nas", "me@nas", "ssh://me@nas:2222", "me@[::1]"] {
            assert!(SshHost::parse(ok).is_some(), "{ok}");
        }
        for bad in [
            "",
            "-oProxyCommand=x",
            "nas ls",
            "nas\nls",
            "nas;ls",
            "$(ls)@nas",
        ] {
            assert!(SshHost::parse(bad).is_none(), "{bad:?}");
        }
    }
}
