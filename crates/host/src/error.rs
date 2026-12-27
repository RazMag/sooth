use std::time::Duration;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The machine couldn't be reached, or the connection was lost.
    #[error("{0}")]
    Ssh(SshProblem),
    /// There is no connection right now, so nothing was tried.
    #[error("this machine is offline")]
    Offline,
    #[error("{what} took longer than {} s", .after.as_secs())]
    Timeout { what: String, after: Duration },
    /// A command ran and failed. `message` is its own words.
    #[error("{what} failed: {message}")]
    Failed {
        what: String,
        code: i32,
        message: String,
    },
    /// Something that has to be installed on the machine isn't.
    #[error("{0} is missing on this machine")]
    Missing(String),
    #[error("systemd: {0}")]
    Bus(#[from] zbus::Error),
    /// A program answered with something that makes no sense.
    #[error("unexpected answer from {what}: {detail}")]
    Unexpected { what: String, detail: String },
    #[error("can't run {program}: {source}")]
    Spawn {
        program: &'static str,
        source: std::io::Error,
    },
}

impl From<zbus::fdo::Error> for Error {
    fn from(e: zbus::fdo::Error) -> Self {
        Self::Bus(e.into())
    }
}

/// What `ssh` said went wrong. Each kind needs something else from the user,
/// so they are told apart; the text is ssh's own.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SshProblem {
    /// Never connected to before. The user has to accept its key.
    #[error("this machine's key isn't known yet")]
    UnknownKey(String),
    /// The key differs from the known one: reinstalled, or someone in between.
    /// All that ssh said, because it says how to remove the old one.
    #[error("{0}")]
    ChangedKey(String),
    #[error("the machine refused the login: {0}")]
    Refused(String),
    #[error("can't reach the machine: {0}")]
    Unreachable(String),
}

impl SshProblem {
    pub(crate) fn from_stderr(stderr: &str) -> Self {
        let text = stderr.trim();
        let last = text
            .lines()
            .map(str::trim)
            .rfind(|l| !l.is_empty())
            .unwrap_or("the connection was closed")
            .to_string();
        // Checked first: ssh prints both this and "verification failed".
        if text.contains("IDENTIFICATION HAS CHANGED") {
            Self::ChangedKey(text.to_string())
        } else if text.contains("Host key verification failed")
            || text.contains("host key is known")
        {
            Self::UnknownKey(text.to_string())
        } else if text.contains("Permission denied") || text.contains("Too many authentication") {
            Self::Refused(last)
        } else {
            Self::Unreachable(last)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_messages_are_told_apart() {
        let unknown = "No ED25519 host key is known for nas and you have requested strict checking.\nHost key verification failed.\n";
        assert!(matches!(
            SshProblem::from_stderr(unknown),
            SshProblem::UnknownKey(_)
        ));
        let changed =
            "@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @\nHost key verification failed.\n";
        assert!(matches!(
            SshProblem::from_stderr(changed),
            SshProblem::ChangedKey(_)
        ));
        assert_eq!(
            SshProblem::from_stderr("me@nas: Permission denied (publickey).\n"),
            SshProblem::Refused("me@nas: Permission denied (publickey).".into())
        );
        assert_eq!(
            SshProblem::from_stderr("ssh: connect to host nas port 22: Connection refused\n\n"),
            SshProblem::Unreachable("ssh: connect to host nas port 22: Connection refused".into())
        );
        assert_eq!(
            SshProblem::from_stderr(""),
            SshProblem::Unreachable("the connection was closed".into())
        );
    }
}
