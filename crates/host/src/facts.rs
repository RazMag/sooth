//! What a machine is and has.

use std::collections::HashMap;
use std::fmt;

use crate::check::GENERATOR;
use crate::{Cmd, Result, Transport};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    pub hostname: String,
    pub user: String,
    /// Such as `Debian GNU/Linux 13 (trixie)`.
    pub system: String,
    /// `None` if podman isn't installed.
    pub podman: Option<Version>,
    pub systemd: Option<Version>,
    /// Whether podman's generator, which reads the quadlets, is there.
    pub generator: bool,
    /// Whether the user's services run without a login. Without it nothing
    /// starts at boot.
    pub linger: bool,
    /// Whether SELinux restricts containers.
    pub selinux: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    /// The first number in `text`, as in `podman version 5.4.2` or
    /// `systemd 257 (257.13-1~deb13u1)`.
    fn find(text: &str) -> Option<Self> {
        let word = text
            .split_whitespace()
            .find(|w| w.starts_with(|c: char| c.is_ascii_digit()))?;
        let mut parts = word
            .split(|c: char| !c.is_ascii_digit())
            .map(|p| p.parse().unwrap_or(0));
        Some(Self {
            major: parts.next()?,
            minor: parts.next().unwrap_or(0),
            patch: parts.next().unwrap_or(0),
        })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl Transport {
    pub async fn facts(&self) -> Result<Facts> {
        let script = r#"
say() { printf '%s=%s\n' "$1" "$2"; }
say hostname "$(uname -n)"
say user "$(id -un)"
say system "$(. /etc/os-release && printf %s "$PRETTY_NAME")"
say podman "$(podman --version 2>/dev/null)"
say systemd "$(systemctl --version | head -n 1)"
say generator "$g"
say linger "$(loginctl show-user "$(id -un)" --property=Linger --value 2>/dev/null)"
say selinux "$(cat /sys/fs/selinux/enforce 2>/dev/null)"
"#;
        let cmd = Cmd::script("looking at the machine", &format!("{GENERATOR}{script}"));
        Ok(read(&self.run(cmd).await?.text()))
    }
}

fn read(output: &str) -> Facts {
    let all: HashMap<&str, &str> = output.lines().filter_map(|l| l.split_once('=')).collect();
    let get = |key: &str| all.get(key).copied().unwrap_or_default();
    Facts {
        hostname: get("hostname").to_string(),
        user: get("user").to_string(),
        system: get("system").to_string(),
        podman: Version::find(get("podman")),
        systemd: Version::find(get("systemd")),
        generator: !get("generator").is_empty(),
        linger: get("linger") == "yes",
        selinux: get("selinux") == "1",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        let v = |major, minor, patch| {
            Some(Version {
                major,
                minor,
                patch,
            })
        };
        assert_eq!(Version::find("podman version 5.4.2"), v(5, 4, 2));
        assert_eq!(Version::find("podman version 6.3.0-dev"), v(6, 3, 0));
        assert_eq!(
            Version::find("systemd 257 (257.13-1~deb13u1)"),
            v(257, 0, 0)
        );
        assert_eq!(Version::find(""), None);
        assert!(v(5, 10, 0) > v(5, 4, 2));
    }

    #[test]
    fn a_bare_machine() {
        let facts = read("hostname=pi\npodman=\nlinger=no\n");
        assert_eq!(facts.hostname, "pi");
        assert_eq!(facts.podman, None);
        assert!(!facts.generator && !facts.linger && !facts.selinux);
    }
}
