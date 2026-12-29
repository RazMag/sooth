//! What a service said.

use quadlet::ServiceName;
use serde_json::Value;

use crate::{Cmd, Lines, Result, Transport};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogLine {
    /// Microseconds since 1970.
    pub time: u64,
    /// Which run of the service it is from. A new one begins at every start.
    pub run: Option<String>,
    /// The program that said it.
    pub program: String,
    pub message: String,
}

/// See [`Transport::follow_logs`].
#[derive(Debug)]
pub struct Logs(Lines);

impl Logs {
    /// The next line. Safe to use in `select!`.
    pub async fn next(&mut self) -> Result<Option<LogLine>> {
        while let Some(line) = self.0.next().await? {
            if let Some(line) = read(&line) {
                return Ok(Some(line));
            }
        }
        Ok(None)
    }
}

impl Transport {
    /// The last `lines` lines a service wrote.
    pub async fn logs(&self, service: &ServiceName, lines: u32) -> Result<Vec<LogLine>> {
        let out = self.run(journalctl(service, lines, &[])).await?;
        Ok(out.text().lines().filter_map(read).collect())
    }

    /// The last `lines` lines, then every new one, with none missed in
    /// between. Ends when dropped.
    pub async fn follow_logs(&self, service: &ServiceName, lines: u32) -> Result<Logs> {
        let cmd = journalctl(service, lines, &["--follow"]);
        Ok(Logs(self.stream(cmd).await?))
    }
}

/// What a service said last in its last run. That is usually why it failed. What systemd and podman say
/// about it is left out: they only tell that it did. So is the container's id, which `podman run`
/// prints in the service's name.
pub fn last_words(lines: &[LogLine]) -> Option<&str> {
    let run = lines.iter().rev().find_map(|line| line.run.as_deref());
    // What a short-lived process says can be without it, so the order counts too.
    let mut last = lines
        .iter()
        .rev()
        .take_while(|line| line.run.is_none() || line.run.as_deref() == run);
    let is_id = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
    last.find_map(|line| {
        let message = line.message.trim();
        let own = !["systemd", "podman"].contains(&line.program.as_str());
        (own && !message.is_empty() && !is_id(message)).then_some(message)
    })
}

fn journalctl(service: &ServiceName, lines: u32, more: &[&str]) -> Cmd {
    let lines = format!("--lines={lines}");
    let unit = format!("--unit={service}");
    let mut argv = vec![
        "journalctl",
        "--user",
        "--no-pager",
        "--output=json",
        // The rest is ten times as much.
        "--output-fields=MESSAGE,_SYSTEMD_INVOCATION_ID,USER_INVOCATION_ID,\
         INVOCATION_ID,SYSLOG_IDENTIFIER,_COMM",
        &lines,
        &unit,
    ];
    argv.extend(more);
    Cmd::program(&argv)
}

/// One line of `--output=json`. `None` if there is no message in it.
fn read(line: &str) -> Option<LogLine> {
    let entry: Value = serde_json::from_str(line).ok()?;
    let field = |name: &str| entry.get(name)?.as_str().filter(|s| !s.is_empty());
    let message = match entry.get("MESSAGE")? {
        Value::String(s) => s.clone(),
        // Anything but plain text comes as a list of bytes.
        Value::Array(bytes) => {
            let bytes = bytes.iter().filter_map(|b| u8::try_from(b.as_u64()?).ok());
            String::from_utf8_lossy(&bytes.collect::<Vec<u8>>()).into_owned()
        }
        _ => return None,
    };
    Some(LogLine {
        time: field("__REALTIME_TIMESTAMP")?.parse().ok()?,
        // The service's own lines have the first; systemd's lines about it
        // ("Started …") have one of the others.
        run: field("_SYSTEMD_INVOCATION_ID")
            .filter(|_| field("USER_INVOCATION_ID").is_none())
            .or_else(|| field("USER_INVOCATION_ID"))
            .or_else(|| field("INVOCATION_ID"))
            .map(str::to_string),
        program: field("SYSLOG_IDENTIFIER")
            .or_else(|| field("_COMM"))
            .unwrap_or_default()
            .to_string(),
        message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_an_entry() {
        let line = r#"{"__REALTIME_TIMESTAMP":"17","MESSAGE":"hi","_SYSTEMD_INVOCATION_ID":"r1","SYSLOG_IDENTIFIER":"web"}"#;
        assert_eq!(
            read(line),
            Some(LogLine {
                time: 17,
                run: Some("r1".into()),
                program: "web".into(),
                message: "hi".into(),
            })
        );
    }

    #[test]
    fn systemds_own_lines_belong_to_the_run_they_are_about() {
        let line = r#"{"__REALTIME_TIMESTAMP":"1","MESSAGE":"Started web","_SYSTEMD_INVOCATION_ID":"manager","USER_INVOCATION_ID":"r1"}"#;
        assert_eq!(read(line).unwrap().run.as_deref(), Some("r1"));
    }

    #[test]
    fn the_last_words_are_its_own() {
        let line = |program: &str, message: &str| LogLine {
            time: 1,
            run: None,
            program: program.to_string(),
            message: message.to_string(),
        };
        let log = [
            line("web", "listening"),
            line("web", "can't open /data"),
            line("web", " "),
            line("web", &"0a".repeat(32)),
            line("podman", "container died"),
            line("systemd", "web.service: Failed with result 'exit-code'."),
        ];
        assert_eq!(last_words(&log), Some("can't open /data"));
        assert_eq!(last_words(&log[2..]), None);
        // Another run failed for another reason, maybe.
        let of = |run: &str, message: &str| LogLine {
            run: Some(run.to_string()),
            ..line("systemd", message)
        };
        let failed = "web.service: Failed with result 'exit-code'.";
        let mut log = vec![line("web", "old"), of("r1", failed), of("r2", "Starting")];
        log.push(of("r2", failed));
        assert_eq!(last_words(&log), None);
        log.insert(3, line("web", "new"));
        assert_eq!(last_words(&log), Some("new"));
    }

    #[test]
    fn bytes_and_missing_messages() {
        let line = r#"{"__REALTIME_TIMESTAMP":"1","MESSAGE":[27,91,109,255]}"#;
        assert_eq!(read(line).unwrap().message, "\u{1b}[m\u{fffd}");
        assert_eq!(read(r#"{"__REALTIME_TIMESTAMP":"1","MESSAGE":null}"#), None);
        assert_eq!(read("-- No entries --"), None);
    }
}
