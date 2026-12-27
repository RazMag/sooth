//! Messages about services that have failed. The machine sends them itself, so
//! they come without sooth too:
//!
//! - a default for each kind of quadlet has systemd start `sooth-alert@.service`
//!   when one of them fails. It's an ordinary drop-in, such as
//!   `container.d/50-sooth-alert.conf`.
//! - that runs `~/.config/sooth/alert.sh`, which sends the message with `curl`.
//! - where to is in `alert.conf` next to it, which only the user can read.

use std::time::Duration;

use quadlet::UnitKind;

use crate::command::quote;
use crate::files::FilePath;
use crate::model::Snapshot;
use crate::{Cmd, Error, Result, Transport};

/// The name of the defaults. Someone who wants no alerts about a quadlet gives it
/// an empty drop-in of this name.
pub const DROP_IN: &str = "50-sooth-alert.conf";

pub(crate) const DROP_IN_TEXT: &str = "\
# Written by sooth: tells you when one of these fails.
[Unit]
OnFailure=sooth-alert@%n.service
";

const SCRIPT: &str = include_str!("alert.sh");

/// `%i` is the whole name of the service that failed.
const UNIT: &str = "\
# Written by sooth. Quadlets start it with OnFailure= when they fail.
[Unit]
Description=Tell that %i has failed

[Service]
Type=exec
ExecStart=/bin/sh \"%E/sooth/alert.sh\" %i
";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    /// <https://ntfy.sh>, or a server of one's own.
    Ntfy,
    /// Any address that takes JSON.
    Webhook,
}

/// Where alerts go. Its address can be a secret, and `Debug` leaves it out.
#[derive(Clone, PartialEq, Eq)]
pub struct Target {
    pub kind: TargetKind,
    pub url: String,
    pub token: Option<String>,
}

impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Target({:?})", self.kind)
    }
}

impl Target {
    /// The error says what's wrong with it.
    pub fn new(kind: TargetKind, url: &str, token: Option<&str>) -> Result<Self, &'static str> {
        // Both end up between quotes.
        let plain = |text: &str| {
            let odd = |c: char| c.is_control() || c.is_whitespace() || "\"'\\".contains(c);
            text.len() <= 2000 && !text.contains(odd)
        };
        let (url, token) = (url.trim(), token.unwrap_or_default().trim());
        let rest = ["https://", "http://"]
            .iter()
            .find_map(|p| url.strip_prefix(p));
        let rest = rest.filter(|rest| plain(url) && !rest.is_empty() && !rest.starts_with('/'));
        let Some(rest) = rest else {
            return Err(
                "the address has to begin with https:// or http://, and have no spaces or quotes",
            );
        };
        let topic = rest
            .split_once('/')
            .is_some_and(|(_, topic)| !topic.is_empty());
        if kind == TargetKind::Ntfy && !topic {
            return Err("the address has to end in a topic, such as https://ntfy.sh/my-topic");
        }
        if !plain(token) {
            return Err("a token has no spaces or quotes");
        }
        Ok(Self {
            kind,
            url: url.to_string(),
            token: Some(token.to_string()).filter(|token| !token.is_empty()),
        })
    }

    /// Which machine gets them. That is no secret, unlike the rest of the address.
    pub fn host(&self) -> &str {
        let rest = self.url.split_once("://").map_or("", |(_, rest)| rest);
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        host.rsplit('@').next().unwrap_or_default()
    }

    /// `alert.conf`, for `sh`.
    fn text(&self) -> String {
        let kind = match self.kind {
            TargetKind::Ntfy => "ntfy",
            TargetKind::Webhook => "webhook",
        };
        format!(
            "# Written by sooth. Where alerts go. sh reads this.\nkind={kind}\nurl={}\ntoken={}\n",
            quote(&self.url),
            quote(self.token.as_deref().unwrap_or_default()),
        )
    }

    fn parse(text: &str) -> Option<Self> {
        let value = |name: &str| {
            let mut lines = text.lines().rev();
            let value = lines.find_map(|line| line.strip_prefix(name)?.strip_prefix('='))?;
            let quoted = value.strip_prefix('\'').and_then(|v| v.strip_suffix('\''));
            Some(quoted.unwrap_or(value))
        };
        let kind = match value("kind")? {
            "ntfy" => TargetKind::Ntfy,
            "webhook" => TargetKind::Webhook,
            _ => return None,
        };
        Self::new(kind, value("url")?, value("token")).ok()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alerts {
    pub state: AlertState,
    pub to: Option<Target>,
    /// Whether `curl` is there, which sends them.
    pub curl: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertState {
    Off,
    On,
    /// Something is missing, or not as this version of sooth would write it.
    Incomplete,
}

/// The defaults that turn alerts on. A quadlet that only pulls an image counts
/// too: without it a container doesn't start, and that isn't a failure of its own.
pub(crate) fn drop_ins() -> impl Iterator<Item = FilePath> {
    let path = |kind: UnitKind| FilePath::parse(&format!("{}.d/{DROP_IN}", kind.extension()));
    UnitKind::ALL.into_iter().filter_map(path)
}

/// What is on the machine besides the defaults.
pub(crate) struct Installed {
    curl: bool,
    target: String,
    script: String,
    unit: String,
}

impl Installed {
    /// Where alerts go so far.
    pub(crate) fn to(&self) -> Option<Target> {
        Target::parse(&self.target)
    }

    pub(crate) fn with(self, snapshot: &Snapshot) -> Alerts {
        let default = |path| snapshot.folder.drop_ins.get(&path).map(String::as_str);
        let texts: Vec<_> = drop_ins().map(default).collect();
        let to = self.to();
        let complete = to.is_some()
            && self.script == SCRIPT
            && self.unit == UNIT
            && texts.iter().all(|text| *text == Some(DROP_IN_TEXT));
        let nothing = [&self.target, &self.script, &self.unit]
            .iter()
            .all(|text| text.is_empty())
            && texts.iter().all(Option::is_none);
        Alerts {
            state: match (complete, nothing) {
                (true, _) => AlertState::On,
                (_, true) => AlertState::Off,
                _ => AlertState::Incomplete,
            },
            to,
            curl: self.curl,
        }
    }
}

const PRELUDE: &str = r#"
c=${XDG_CONFIG_HOME:-$HOME/.config}
conf=$c/sooth/alert.conf script=$c/sooth/alert.sh unit=$c/systemd/user/sooth-alert@.service
"#;

fn script(what: &str, script: &str) -> Cmd {
    Cmd::script(what, &format!("{PRELUDE}{script}"))
}

impl Transport {
    pub(crate) async fn read_alerts(&self) -> Result<Installed> {
        let read = r#"
if command -v curl >/dev/null; then echo yes; fi
for f in "$conf" "$script" "$unit"; do
  printf '\0'
  if [ -e "$f" ]; then cat -- "$f" || exit; fi
done
"#;
        let text = self.run(script("reading alerts", read)).await?.text();
        let mut parts = text.split('\0').map(str::to_string);
        let mut next = || parts.next().unwrap_or_default();
        Ok(Installed {
            curl: !next().is_empty(),
            target: next(),
            script: next(),
            unit: next(),
        })
    }

    /// Everything but the defaults.
    pub(crate) async fn write_alerts(&self, to: &Target) -> Result<()> {
        let write = r#"
put() {
  mkdir -p -- "${2%/*}" && t=$(mktemp -- "${2%/*}/.sooth-XXXXXX") || exit 1
  printf %s "$3" > "$t" && chmod "$1" -- "$t" && mv -fT -- "$t" "$2" || { rm -f -- "$t"; exit 1; }
}
put 600 "$conf" "$1"
put 644 "$script" "$2"
put 644 "$unit" "$3"
"#;
        let cmd = script("writing alerts", write)
            .arg(to.text())
            .arg(SCRIPT)
            .arg(UNIT);
        self.run(cmd).await.map(|_| ())
    }

    /// Those that wait for a service to stay up end too.
    pub(crate) async fn delete_alerts(&self) -> Result<()> {
        let delete = r#"
systemctl --user stop 'sooth-alert@*.service' || exit
rm -f -- "$conf" "$script" "$unit" || exit
rmdir -- "${conf%/*}" 2>/dev/null
exit 0
"#;
        self.run(script("removing alerts", delete))
            .await
            .map(|_| ())
    }

    /// Sends a message, in the same way as when something fails.
    pub(crate) async fn test_alert(&self) -> Result<()> {
        let cmd = script("sending a test", "exec sh \"$script\" --test");
        self.run(cmd.timeout(Duration::from_secs(25)))
            .await
            .map(|_| ())
    }
}

/// Without it nothing could be sent.
pub(crate) fn needs_curl(installed: &Installed) -> Result<()> {
    installed
        .curl
        .then_some(())
        .ok_or_else(|| Error::Missing("curl".to_string()))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::{fs, thread};

    use super::*;

    fn target(kind: TargetKind, token: Option<&str>) -> Target {
        Target::new(kind, "https://ntfy.sh/a-b?x=$(id)&y=`", token).unwrap()
    }

    #[test]
    fn where_to() {
        let new = |kind, url| Target::new(kind, url, None);
        assert!(new(TargetKind::Webhook, " https://a.example ").is_ok());
        assert!(new(TargetKind::Ntfy, "http://192.0.2.1:80/topic").is_ok());
        for bad in [
            "",
            "ntfy.sh/a",
            "https://",
            "https:///a",
            "ftp://a/b",
            "https://a/b c",
            "https://a/\"",
            "https://a/\\",
        ] {
            assert!(new(TargetKind::Webhook, bad).is_err(), "{bad}");
        }
        for bad in ["https://ntfy.sh", "https://ntfy.sh/"] {
            assert!(new(TargetKind::Ntfy, bad).is_err(), "{bad}");
        }
        assert!(Target::new(TargetKind::Ntfy, "https://a/b", Some("a\nb")).is_err());
        assert_eq!(
            Target::new(TargetKind::Ntfy, "https://a/b", Some(" "))
                .unwrap()
                .token,
            None
        );
        for to in [
            target(TargetKind::Ntfy, Some("tk_1")),
            target(TargetKind::Webhook, None),
        ] {
            assert_eq!(Target::parse(&to.text()), Some(to));
        }
        assert_eq!(Target::parse("kind=ntfy\n"), None);
        let host = |url| new(TargetKind::Webhook, url).unwrap().host().to_string();
        assert_eq!(
            host("https://me:pw@a.example:8443/secret"),
            "a.example:8443"
        );
        assert_eq!(host("http://a.example?secret"), "a.example");
        assert!(!format!("{:?}", target(TargetKind::Ntfy, None)).contains("a-b"));
    }

    /// Runs the script with stand-ins. `systemctl` answers with the files of the
    /// folder, and `curl` notes what it is told. Each `sleep` calls `step`.
    fn sent(to: &Target, arg: &str, properties: &[(&str, &str)], step: &str) -> Vec<String> {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| fs::write(dir.path().join(name), text).unwrap();
        write("alert.conf", &to.text());
        write("alert.sh", SCRIPT);
        let all = [
            ("ExecStop", ""),
            (
                "ExecMainExitTimestamp",
                "Sun 2026-12-27 19:52:10.500000 UTC",
            ),
            ("Result", "exit-code"),
            ("NRestarts", "0"),
            ("SubState", "failed"),
        ];
        for (name, value) in all.iter().chain(properties) {
            write(name, value);
        }
        let programs = [
            (
                "systemctl",
                "for a; do case $a in --property=*) cat \"${0%/*}/${a#--property=}\";; esac; done",
            ),
            (
                "curl",
                "{ cat; printf '%s\\n' \"$@\"; } | tee -a \"${0%/*}/all\" >/dev/null; echo ==== >> \"${0%/*}/all\"",
            ),
            ("uname", "echo nas"),
            (
                "sleep",
                &format!(
                    "cd \"${{0%/*}}\"; n=$(cat n 2>/dev/null); n=$((n + 1)); echo $n > n; [ $n -lt 9 ] || exit 1; {step}"
                ),
            ),
        ];
        for (name, text) in programs {
            write(name, &format!("#!/bin/sh\n{text}\n"));
            let path = dir.path().join(name);
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        run(dir.path(), arg);
        let all = fs::read_to_string(dir.path().join("all")).unwrap_or_default();
        let messages = all.split("====\n").filter(|m| !m.is_empty());
        messages.map(str::to_string).collect()
    }

    fn run(dir: &Path, arg: &str) {
        let path = format!("{}:/usr/bin:/bin", dir.display());
        // A file that is being written while another test starts a program can't
        // be run for a moment.
        for _ in 0..50 {
            let mut command = Command::new("/bin/sh");
            command.arg(dir.join("alert.sh")).arg(arg);
            let command = command.env_clear().env("PATH", &path).stdin(Stdio::null());
            let out = command.output().unwrap();
            let error = String::from_utf8_lossy(&out.stderr).into_owned();
            if !error.contains("Text file busy") {
                return assert_eq!(error, "");
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("can't run the script");
    }

    #[test]
    fn what_is_sent() {
        let ntfy = target(TargetKind::Ntfy, Some("tk_1"));
        let test = sent(&ntfy, "--test", &[], "");
        assert_eq!(test.len(), 1);
        let begins =
            "url = \"https://ntfy.sh/a-b?x=$(id)&y=`\"\nheader = \"Authorization: Bearer tk_1\"\n";
        assert!(test[0].starts_with(begins), "{}", test[0]);
        assert!(test[0].contains("\nTitle: Test from nas\n"));

        let failed = [("ActiveState", "failed")];
        let hook = target(TargetKind::Webhook, None);
        let all = sent(&hook, r"a\x2db.service", &failed, "");
        assert_eq!(all.len(), 1);
        assert!(!all[0].contains("Authorization"));
        let json = all[0].lines().find(|line| line.starts_with('{')).unwrap();
        let json: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(json["title"], r"a\x2db failed on nas");
        let message = "Systemd says: exit-code. It isn't running.";
        assert_eq!(json["message"], message);
        assert_eq!(json["content"], format!(r"a\x2db failed on nas. {message}"));
    }

    #[test]
    fn once_for_each_failure() {
        let ntfy = target(TargetKind::Ntfy, None);
        let sent = |properties: &[_], step| sent(&ntfy, "web.service", properties, step).len();
        let restarting = [("ActiveState", "activating"), ("SubState", "auto-restart")];
        // It goes on failing until the test ends it.
        assert_eq!(sent(&restarting, ""), 1);
        assert_eq!(
            sent(&restarting, "[ $n -lt 4 ] || echo failed > ActiveState"),
            2
        );
        assert_eq!(
            sent(&restarting, "[ $n -lt 4 ] || echo inactive > ActiveState"),
            1
        );
        let up = [
            ("ActiveState", "active"),
            ("SubState", "running"),
            ("NRestarts", "2"),
            ("ActiveEnterTimestamp", "@1000"),
        ];
        assert_eq!(
            sent(
                &up,
                "[ $n -lt 4 ] || echo should not get here > ActiveState"
            ),
            1
        );
    }

    #[test]
    fn not_if_someone_did_it() {
        let ntfy = target(TargetKind::Ntfy, None);
        let sent = |properties: &[(&str, &str)]| sent(&ntfy, "web.service", properties, "").len();
        let stop = |at: &str| {
            format!("{{ path=/usr/bin/podman ; start_time=[{at}] ; stop_time=[n/a] ; pid=0 }}")
        };
        for (at, expected) in [
            ("Sun 2026-12-27 19:52:10.400000 UTC", 0),
            ("Sun 2026-12-27 19:52:10.600000 UTC", 1),
            ("n/a", 1),
        ] {
            let stop = stop(at);
            assert_eq!(
                sent(&[("ActiveState", "failed"), ("ExecStop", &stop)]),
                expected,
                "{at}"
            );
        }
        assert_eq!(
            sent(&[("ActiveState", "active"), ("SubState", "running")]),
            0
        );
    }

    #[test]
    fn whether_they_are_on() {
        let to = target(TargetKind::Ntfy, None);
        let installed = |script: &str| Installed {
            curl: true,
            target: to.text(),
            script: script.to_string(),
            unit: UNIT.to_string(),
        };
        let mut snapshot = Snapshot::new();
        let folder = crate::model::Folder {
            drop_ins: drop_ins()
                .map(|path| (path, DROP_IN_TEXT.to_string()))
                .collect(),
            ..Default::default()
        };
        assert_eq!(folder.drop_ins.len(), 7);
        assert_eq!(
            installed(SCRIPT).with(&snapshot).state,
            AlertState::Incomplete
        );
        snapshot.folder = std::sync::Arc::new(folder);
        assert_eq!(installed(SCRIPT).with(&snapshot).state, AlertState::On);
        assert_eq!(
            installed("older").with(&snapshot).state,
            AlertState::Incomplete
        );
        let none = || Installed {
            curl: false,
            target: String::new(),
            script: String::new(),
            unit: String::new(),
        };
        assert_eq!(none().with(&snapshot).state, AlertState::Incomplete);
        assert_eq!(none().with(&Snapshot::new()).state, AlertState::Off);
    }
}
