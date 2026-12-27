//! What to run on a machine.

use std::fmt;
use std::time::Duration;

/// A shell script and its arguments.
///
/// It is sent to `sh -s` over standard input, never as an argument. So the
/// login shell on the other side (fish, say) has nothing of ours to parse, and
/// neither the script nor its arguments show up in a process list.
///
/// Values that change go in through [`arg`](Self::arg) and are used as `"$1"`,
/// never pasted into the script. To hand one to a program's standard input
/// use `printf %s "$1" | program`: `printf` is part of the shell, so a secret
/// still isn't an argument of any process.
///
/// Scripts have to be plain POSIX `sh`, with GNU tools.
#[derive(Clone)]
pub struct Cmd {
    /// For messages, such as `podman pull`.
    pub(crate) what: String,
    script: String,
    args: Vec<String>,
    pub(crate) timeout: Duration,
}

/// Long enough for a slow machine far away; anything that has reason to take
/// longer says so.
const TIMEOUT: Duration = Duration::from_secs(20);

/// Leaves out the arguments, which can be secrets.
impl fmt::Debug for Cmd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Cmd({})", self.what)
    }
}

impl Cmd {
    pub fn script(what: &str, script: &str) -> Self {
        Self {
            what: what.to_string(),
            script: script.to_string(),
            args: Vec::new(),
            timeout: TIMEOUT,
        }
    }

    /// One program with its arguments.
    pub fn program(argv: &[&str]) -> Self {
        let what: Vec<&str> = argv.iter().take(2).copied().collect();
        let mut cmd = Self::script(&what.join(" "), "exec \"$@\"");
        cmd.args = argv.iter().map(|a| a.to_string()).collect();
        cmd
    }

    pub fn arg(mut self, value: impl Into<String>) -> Self {
        self.args.push(value.into());
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// The text for `sh -s`, run to its end.
    pub(crate) fn text(&self) -> String {
        // Inside braces the shell reads everything before it runs anything, so
        // a connection lost half way leaves nothing half done. 255 is what ssh
        // itself exits with, so the script may not.
        format!(
            "{{\n{}(\n{}\n) </dev/null\nr=$?\n[ $r = 255 ] && r=254\nexit $r\n}}\n",
            self.preamble(),
            self.script
        )
    }

    /// The text for `sh -s`, for a program that runs until standard input is
    /// closed. Without that, a program with nothing to say would outlive the
    /// connection, waiting for something to say. The script has to end in
    /// `exec`, so that it's the program itself that is stopped.
    pub(crate) fn stream_text(&self) -> String {
        format!(
            "{{\nexec 3<&0\n{}(\n{}\n) </dev/null 3<&- & p=$!\n\
             {{ cat <&3; kill $p; }} >/dev/null 2>&1 &\n\
             wait $p\nr=$?\n[ $r = 255 ] && r=254\nexit $r\n}}\n",
            self.preamble(),
            self.script
        )
    }

    fn preamble(&self) -> String {
        let args: String = self.args.iter().map(|a| format!(" {}", quote(a))).collect();
        format!(
            "printf '\\036' >&2\n\
             export LC_ALL=C.UTF-8 \
             XDG_RUNTIME_DIR=\"${{XDG_RUNTIME_DIR:-/run/user/$(id -u)}}\"\n\
             export DBUS_SESSION_BUS_ADDRESS=\"unix:path=$XDG_RUNTIME_DIR/bus\"\n\
             set --{args}\n"
        )
    }
}

/// What the script itself said on standard error. Before the mark it begins with
/// comes what `ssh` or the login shell had to say, as when `ssh` can't share a
/// connection. Without a mark the script never ran, and all of it matters.
pub(crate) fn own(stderr: &str) -> &str {
    stderr
        .split_once('\u{1e}')
        .map_or(stderr, |(_, own)| own)
        .trim()
}

/// `value` as one word of shell. A NUL can't be passed to a program at all, so
/// it is dropped.
pub(crate) fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\0', "").replace('\'', r"'\''"))
}

#[derive(Debug, Clone)]
pub struct Output {
    /// 0 for success.
    pub code: i32,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

impl Output {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting() {
        assert_eq!(quote(""), "''");
        assert_eq!(quote("a b"), "'a b'");
        assert_eq!(quote("it's"), r"'it'\''s'");
        assert_eq!(quote("$(rm) `x` \\ \"\n"), "'$(rm) `x` \\ \"\n'");
    }

    #[test]
    fn only_the_scripts_own_words() {
        assert_eq!(own("mux: refused\n\u{1e}no such image\n"), "no such image");
        assert_eq!(own("Connection refused\n"), "Connection refused");
        let script = Cmd::script("test", "echo no >&2").text();
        let sh = std::process::Command::new("sh")
            .args(["-c", &script])
            .output();
        let stderr = String::from_utf8(sh.unwrap().stderr).unwrap();
        assert_eq!(stderr, "\u{1e}no\n");
    }

    #[test]
    fn secrets_stay_out_of_messages() {
        let cmd = Cmd::script("podman secret create", "printf %s \"$1\" | x").arg("hunter2");
        assert_eq!(format!("{cmd:?}"), "Cmd(podman secret create)");
        assert!(cmd.text().contains("'hunter2'"));
    }
}
