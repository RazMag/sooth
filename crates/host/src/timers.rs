//! What the user's systemd starts by the clock.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use futures_util::StreamExt;
use serde::Deserialize;

use crate::systemd::{Active, Systemd};
use crate::{Cmd, Error, Machine, Result, Transport};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timer {
    /// With `.timer`.
    pub name: String,
    pub description: String,
    /// What it waits for, any of them.
    pub waits_for: Vec<When>,
    /// The unit it starts, mostly a service.
    pub starts: String,
    /// The timer's own state. If it isn't active it starts nothing.
    pub active: Active,
    /// Whether it's active again after the machine has restarted.
    pub starts_at_boot: bool,
    /// In microseconds since 1970, as is `last`. `None` if nothing is planned, for
    /// example while what it starts still runs.
    pub next: Option<u64>,
    pub last: Option<u64>,
    /// `None` if that isn't a service.
    pub run: Option<Run>,
}

/// The last run of what a timer starts, whoever has started it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub active: Active,
    /// `success`, or what went wrong, such as `exit-code`. Also `success` if it
    /// hasn't run since the machine was started.
    pub result: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum When {
    /// `OnCalendar=`, in systemd's own full form, in the machine's time.
    Calendar(String),
    /// So long after something.
    After(Duration, Since),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Since {
    /// `OnActiveSec=`: the timer was turned on.
    TimerStarted,
    /// `OnBootSec=`
    Boot,
    /// `OnStartupSec=`: the user's systemd was started.
    Login,
    /// `OnUnitActiveSec=`: the last run began.
    Began,
    /// `OnUnitInactiveSec=`: the last run was over.
    Ended,
}

/// What systemd says of a timer, without the dates.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct TimerUnit {
    /// Whether there is such a timer. A masked one is there, but can't be used.
    pub(crate) exists: bool,
    pub(crate) description: String,
    pub(crate) state: String,
    pub(crate) wanted_by: Vec<String>,
    pub(crate) starts: String,
    pub(crate) calendar: Vec<(String, String, u64)>,
    pub(crate) monotonic: Vec<(String, u64, u64)>,
    pub(crate) run: Option<Run>,
}

/// Microseconds since 1970. Null, 0 and the highest number all mean none.
#[derive(Debug, Deserialize)]
struct Dates {
    unit: String,
    next: Option<u64>,
    last: Option<u64>,
}

/// So many timers are asked about at once.
const AT_ONCE: usize = 8;

impl Machine {
    /// All timers that are on, and those someone has made that are off. Not those
    /// that come with the system and are off: they are of no interest. Read from the
    /// machine each time, because the dates change with every run.
    pub async fn timers(&self) -> Result<Vec<Timer>> {
        let systemd = self.systemd()?;
        let transport = self.transport()?;
        let (names, dates) = tokio::try_join!(timer_names(&systemd), transport.timer_dates())?;
        let timers = names.into_iter().map(async |name| {
            // One that has just gone is no reason to leave out the others.
            let unit = systemd.timer(&name).await.ok()?;
            Some(put_together(name, unit, &dates))
        });
        let timers = futures_util::stream::iter(timers).buffered(AT_ONCE);
        Ok(timers.filter_map(std::future::ready).collect().await)
    }

    /// `None` if there is no such timer.
    pub(crate) async fn one_timer(&self, name: &str) -> Result<Option<Timer>> {
        let (systemd, transport) = (self.systemd()?, self.transport()?);
        let (unit, dates) = tokio::try_join!(systemd.timer(name), transport.timer_dates())?;
        let there = unit.exists;
        Ok(there.then(|| put_together(name.to_string(), unit, &dates)))
    }
}

async fn timer_names(systemd: &Systemd) -> Result<BTreeSet<String>> {
    let (loaded, files) = tokio::try_join!(systemd.loaded_timers(), systemd.timer_files())?;
    let made = files.into_iter().filter_map(|(path, state)| {
        let name = path.rsplit('/').next()?;
        // A template is no timer yet.
        let is_one = !name.contains("@.") && !state.starts_with("masked");
        (is_one && !comes_with_the_system(&path)).then(|| name.to_string())
    });
    Ok(loaded.into_iter().chain(made).collect())
}

fn comes_with_the_system(path: &str) -> bool {
    let folders = ["/usr/lib/", "/usr/share/", "/lib/", "/nix/"];
    folders.iter().any(|folder| path.starts_with(folder))
}

fn put_together(name: String, unit: TimerUnit, dates: &BTreeMap<String, Dates>) -> Timer {
    let known = |date: Option<u64>| date.filter(|d| *d > 0 && *d != u64::MAX);
    let date = dates.get(&name);
    let calendar = unit
        .calendar
        .into_iter()
        .map(|(_, when, _)| When::Calendar(when));
    let monotonic = unit.monotonic.into_iter().filter_map(|(base, after, _)| {
        let since = match base.as_str() {
            "OnActiveUSec" => Since::TimerStarted,
            "OnBootUSec" => Since::Boot,
            "OnStartupUSec" => Since::Login,
            "OnUnitActiveUSec" => Since::Began,
            "OnUnitInactiveUSec" => Since::Ended,
            _ => return None,
        };
        Some(When::After(Duration::from_micros(after), since))
    });
    Timer {
        waits_for: calendar.chain(monotonic).collect(),
        description: unit.description,
        starts: unit.starts,
        active: Active::parse(&unit.state),
        starts_at_boot: unit.wanted_by.iter().any(|by| by.ends_with(".target")),
        next: known(date.and_then(|d| d.next)),
        last: known(date.and_then(|d| d.last)),
        run: unit.run,
        name,
    }
}

impl Transport {
    /// Systemd plans some timers by a clock that starts with the machine and stops
    /// while it sleeps. Only there can that be turned into a date, and `systemctl`
    /// does so.
    async fn timer_dates(&self) -> Result<BTreeMap<String, Dates>> {
        let list = [
            "systemctl",
            "--user",
            "list-timers",
            "--all",
            "--no-pager",
            "--output=json",
        ];
        let text = self.run(Cmd::program(&list)).await?.text();
        parse(&text)
    }
}

fn parse(text: &str) -> Result<BTreeMap<String, Dates>> {
    let all: Vec<Dates> = serde_json::from_str(text).map_err(|e| Error::Unexpected {
        what: "systemctl list-timers".to_string(),
        detail: e.to_string(),
    })?;
    Ok(all.into_iter().map(|d| (d.unit.clone(), d)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_known_of_a_timer() {
        // From systemd 255.
        let dates = r#"[{"next":1798406710644973,"left":1798406710644973,"last":1798406410629485,"passed":533460988,"unit":"a.timer","activates":"a.service"},
            {"next":null,"left":null,"last":0,"passed":0,"unit":"b.timer","activates":"b.service"}]"#;
        let dates = parse(dates).unwrap();
        let unit = TimerUnit {
            state: "active".to_string(),
            wanted_by: vec!["timers.target".to_string()],
            calendar: vec![("OnCalendar".to_string(), "*-*-* 00:00:00".to_string(), 1)],
            monotonic: vec![
                ("OnUnitActiveUSec".to_string(), 300_000_000, 1),
                ("OnSomethingNewUSec".to_string(), 1, 1),
            ],
            ..TimerUnit::default()
        };
        let a = put_together("a.timer".to_string(), unit, &dates);
        assert_eq!(
            (a.next, a.last),
            (Some(1_798_406_710_644_973), Some(1_798_406_410_629_485))
        );
        assert!(a.starts_at_boot);
        let five = When::After(Duration::from_secs(300), Since::Began);
        assert_eq!(
            a.waits_for,
            [When::Calendar("*-*-* 00:00:00".to_string()), five]
        );
        for name in ["b.timer", "not-loaded.timer"] {
            let b = put_together(name.to_string(), TimerUnit::default(), &dates);
            assert_eq!((b.next, b.last, b.starts_at_boot), (None, None, false));
        }
        assert!(parse("NEXT LEFT").is_err());
    }

    #[test]
    fn whose_they_are() {
        assert!(comes_with_the_system(
            "/usr/lib/systemd/user/podman-auto-update.timer"
        ));
        assert!(!comes_with_the_system(
            "/home/me/.config/systemd/user/backup.timer"
        ));
        assert!(!comes_with_the_system("/etc/systemd/user/backup.timer"));
    }
}
