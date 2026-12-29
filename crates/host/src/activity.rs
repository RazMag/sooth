//! What happened to services lately, from what systemd wrote to the journal.

use std::collections::BTreeMap;

use quadlet::ServiceName;
use serde_json::Value;

use crate::{Cmd, Result, Transport};

/// The ids systemd gives these messages, in every version and language.
const STARTED: &str = "39f53479d3a045ac8e11786248231fbf";
const STOPPING: &str = "de5b426a63be47a7b6ac3eaac82e2f6f";
const STOPPED: &str = "9d1aaa27d60140bd96365438aad20286";
const FAILED: &str = "d9b373ed55a64feb8242e02dbe79a49c";
const NOT_STARTED: &str = "be02cf6855d2428ba40df7e9d022f03d";

/// How far back it goes, and how many messages at most.
const SINCE: &str = "--since=-7d";
const LINES: &str = "--lines=4000";

/// In microseconds. A failure that comes so soon after another one is the same trouble.
const SAME: u64 = 10 * 60 * 1_000_000;
/// The same for the start that belongs to a stop.
const SOON: u64 = 60 * 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Started,
    Stopped,
    Restarted,
    /// It did its work and ended, as a job does.
    Finished,
    Failed,
}

/// One thing that happened, or the same one several times.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub service: ServiceName,
    pub what: What,
    /// The last time, in microseconds since 1970.
    pub at: u64,
    pub times: u32,
    /// Why it failed, such as `exit-code`.
    pub result: Option<String>,
    /// Whether it was started again after it had failed.
    pub again: bool,
}

/// A message of systemd's about a service.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Message {
    id: String,
    service: ServiceName,
    at: u64,
    result: Option<String>,
    text: String,
}

impl Transport {
    /// What happened to these services in the last days, the oldest first.
    pub async fn activity(&self, services: &[&ServiceName]) -> Result<Vec<Event>> {
        if services.is_empty() {
            return Ok(Vec::new());
        }
        let ids =
            [STARTED, STOPPING, STOPPED, FAILED, NOT_STARTED].map(|id| format!("MESSAGE_ID={id}"));
        let units: Vec<_> = services.iter().map(|s| format!("USER_UNIT={s}")).collect();
        let mut argv = vec![
            "journalctl",
            "--user",
            "--no-pager",
            "--quiet",
            "--output=json",
            "--output-fields=MESSAGE,MESSAGE_ID,USER_UNIT,UNIT_RESULT,JOB_RESULT",
            SINCE,
            LINES,
        ];
        // Any of the ids and any of the units.
        argv.extend(ids.iter().chain(&units).map(String::as_str));
        let out = self.run(Cmd::program(&argv)).await?;
        Ok(events(out.text().lines().filter_map(read)))
    }
}

fn read(line: &str) -> Option<Message> {
    let entry: Value = serde_json::from_str(line).ok()?;
    let field = |name: &str| entry.get(name)?.as_str().map(str::to_string);
    Some(Message {
        id: field("MESSAGE_ID")?,
        service: ServiceName::parse(&field("USER_UNIT")?)?,
        at: field("__REALTIME_TIMESTAMP")?.parse().ok()?,
        result: field("UNIT_RESULT").or_else(|| field("JOB_RESULT")),
        text: field("MESSAGE").unwrap_or_default(),
    })
}

/// Puts together what belongs together: a stop and the start after it, and the failures
/// of a service that systemd starts over and over.
fn events(messages: impl Iterator<Item = Message>) -> Vec<Event> {
    #[derive(Default)]
    struct About {
        /// Someone wanted it to stop. Then it's no failure if it doesn't end well.
        stopping: bool,
        /// Where its last event is.
        last: Option<usize>,
    }
    let mut all: Vec<Event> = Vec::new();
    let mut about: BTreeMap<ServiceName, About> = BTreeMap::new();
    for Message {
        id,
        service,
        at,
        result,
        text,
    } in messages
    {
        let about = about.entry(service.clone()).or_default();
        let last = about.last.and_then(|i| all.get_mut(i));
        let within = |event: &Event, time| at.saturating_sub(event.at) <= time;
        let (what, result) = match id.as_str() {
            STOPPING => {
                about.stopping = true;
                continue;
            }
            // Between two tries systemd says it too, but nothing was up then.
            STOPPED if !about.stopping => continue,
            STOPPED => (What::Stopped, None),
            STARTED if text.starts_with("Finished ") => (What::Finished, None),
            STARTED => (What::Started, None),
            FAILED | NOT_STARTED if !about.stopping => (What::Failed, result),
            _ => continue,
        };
        about.stopping = false;
        if let Some(last) = last {
            match (last.what, what) {
                (What::Stopped, What::Started) if within(last, SOON) => {
                    (last.what, last.at) = (What::Restarted, at);
                    continue;
                }
                (What::Failed, What::Started) if within(last, SAME) => {
                    last.again = true;
                    continue;
                }
                (What::Failed, What::Failed) if within(last, SAME) => {
                    // Without a start in between it's one failure, said twice.
                    if last.again {
                        (last.times, last.result) = (last.times + 1, result);
                    }
                    (last.at, last.again) = (at, false);
                    continue;
                }
                (What::Finished, What::Finished) => {
                    (last.times, last.at) = (last.times + 1, at);
                    continue;
                }
                _ => {}
            }
        }
        about.last = Some(all.len());
        all.push(Event {
            service,
            what,
            at,
            times: 1,
            result,
            again: false,
        });
    }
    all.sort_by_key(|event| event.at);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In seconds.
    fn message(at: u64, id: &str, text: &str) -> Message {
        Message {
            id: id.to_string(),
            service: ServiceName::parse("web.service").unwrap(),
            at: at * 1_000_000,
            result: (id == FAILED).then(|| "exit-code".to_string()),
            text: text.to_string(),
        }
    }

    /// As `failed 2x at 9, again`.
    fn told(messages: &[(u64, &str)]) -> Vec<String> {
        let messages = messages.iter().map(|(at, id)| match *id {
            "finished" => message(*at, STARTED, "Finished web."),
            id => message(*at, id, "Started web."),
        });
        let say = |event: Event| {
            let again = if event.again { ", again" } else { "" };
            let (what, times, at) = (event.what, event.times, event.at / 1_000_000);
            format!("{what:?} {times}x at {at}{again}")
        };
        events(messages).into_iter().map(say).collect()
    }

    #[test]
    fn a_stop_and_a_start_are_a_restart() {
        let restart = [(1, STARTED), (99, STOPPING), (99, STOPPED), (100, STARTED)];
        assert_eq!(told(&restart), ["Started 1x at 1", "Restarted 1x at 100"]);
        let later = [(1, STOPPING), (1, STOPPED), (500, STARTED)];
        assert_eq!(told(&later), ["Stopped 1x at 1", "Started 1x at 500"]);
    }

    /// As systemd 255 says it.
    #[test]
    fn one_that_never_stays_up() {
        let crashes = [
            (1, STARTED),
            (2, FAILED),
            (3, STARTED),
            (4, FAILED),
            (5, STARTED),
            (6, FAILED),
            // It gives up.
            (7, FAILED),
            (7, NOT_STARTED),
        ];
        assert_eq!(told(&crashes), ["Started 1x at 1", "Failed 3x at 7"]);
        assert_eq!(
            told(&crashes[..5]),
            ["Started 1x at 1", "Failed 2x at 4, again"]
        );
        // Older ones say this too when they try again.
        let older = [(2, FAILED), (3, STOPPED), (3, STARTED)];
        assert_eq!(told(&older), ["Failed 1x at 2, again"]);
        // Hours later it's another trouble.
        let two = [(2, FAILED), (3, STARTED), (9_000, FAILED)];
        assert_eq!(told(&two), ["Failed 1x at 2, again", "Failed 1x at 9000"]);
    }

    #[test]
    fn being_killed_after_a_stop_is_no_failure() {
        let killed = [(1, STOPPING), (11, FAILED), (11, STOPPED)];
        assert_eq!(told(&killed), ["Stopped 1x at 11"]);
    }

    #[test]
    fn jobs_run_often() {
        let runs = [(1, "finished"), (3600, "finished"), (7200, "finished")];
        assert_eq!(told(&runs), ["Finished 3x at 7200"]);
        // One that couldn't even begin, because of another one.
        assert_eq!(told(&[(5, NOT_STARTED)]), ["Failed 1x at 5"]);
    }

    #[test]
    fn reads_a_message() {
        let line = r#"{"__REALTIME_TIMESTAMP":"17","MESSAGE":"web.service: Failed with result 'exit-code'.","MESSAGE_ID":"d9b373ed55a64feb8242e02dbe79a49c","USER_UNIT":"web.service","UNIT_RESULT":"exit-code"}"#;
        let found = read(line).unwrap();
        assert_eq!((found.at, found.result.as_deref()), (17, Some("exit-code")));
        assert_eq!(read("-- No entries --"), None);
    }
}
