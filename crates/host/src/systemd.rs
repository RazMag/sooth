//! The user's systemd, over D-Bus.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use futures_util::StreamExt;
use quadlet::ServiceName;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use zbus::fdo::PropertiesProxy;
use zbus::names::InterfaceName;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
use zbus::{MatchRule, Message, MessageStream, message};

use crate::timers::{Run as TimerRun, TimerUnit};
use crate::{Bus, Error, Result, Transport};

const UNIT_INTERFACE: &str = "org.freedesktop.systemd1.Unit";
const SERVICE_INTERFACE: &str = "org.freedesktop.systemd1.Service";
const TIMER_INTERFACE: &str = "org.freedesktop.systemd1.Timer";
const UNIT_PATH: &str = "/org/freedesktop/systemd1/unit";

/// How long to wait for a unit to start or stop. Podman may have to download
/// an image first.
const JOB: Duration = Duration::from_secs(15 * 60);

/// How long to wait after a start before believing it. For systemd a container
/// has started once it runs, also if it finds nothing but mistakes in its
/// settings and gives up at once.
pub(crate) const SETTLE: Duration = Duration::from_secs(1);

/// name, description, load state, active state, sub state, followed unit,
/// object path, job id, job type, job path
type ListedUnit = (
    String,
    String,
    String,
    String,
    String,
    String,
    OwnedObjectPath,
    u32,
    String,
    OwnedObjectPath,
);

#[zbus::proxy(
    interface = "org.freedesktop.systemd1.Manager",
    default_service = "org.freedesktop.systemd1",
    default_path = "/org/freedesktop/systemd1"
)]
trait Manager {
    fn subscribe(&self) -> zbus::Result<()>;
    fn reload(&self) -> zbus::Result<()>;
    fn unset_environment(&self, names: &[&str]) -> zbus::Result<()>;
    fn start_unit(&self, name: &str, mode: &str) -> zbus::Result<OwnedObjectPath>;
    fn stop_unit(&self, name: &str, mode: &str) -> zbus::Result<OwnedObjectPath>;
    fn restart_unit(&self, name: &str, mode: &str) -> zbus::Result<OwnedObjectPath>;
    #[allow(clippy::type_complexity)]
    fn start_transient_unit(
        &self,
        name: &str,
        mode: &str,
        properties: &[(&str, Value<'_>)],
        aux: &[(&str, Vec<(&str, Value<'_>)>)],
    ) -> zbus::Result<OwnedObjectPath>;
    fn reset_failed_unit(&self, name: &str) -> zbus::Result<()>;
    fn load_unit(&self, name: &str) -> zbus::Result<OwnedObjectPath>;
    fn list_units_by_names(&self, names: &[&str]) -> zbus::Result<Vec<ListedUnit>>;

    fn list_units_by_patterns(
        &self,
        states: &[&str],
        patterns: &[&str],
    ) -> zbus::Result<Vec<ListedUnit>>;
    /// The path of each file, and whether it's enabled.
    fn list_unit_files_by_patterns(
        &self,
        states: &[&str],
        patterns: &[&str],
    ) -> zbus::Result<Vec<(String, String)>>;

    #[zbus(signal)]
    fn job_removed(
        &self,
        id: u32,
        job: ObjectPath<'_>,
        unit: &str,
        result: &str,
    ) -> zbus::Result<()>;

    #[zbus(property(emits_changed_signal = "false"))]
    fn environment(&self) -> zbus::Result<Vec<String>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Active {
    Active,
    Reloading,
    Inactive,
    Failed,
    Activating,
    Deactivating,
    /// Something newer than this program.
    Other,
}

impl Active {
    pub(crate) fn parse(state: &str) -> Self {
        match state {
            "active" => Self::Active,
            "reloading" | "refreshing" => Self::Reloading,
            "inactive" => Self::Inactive,
            "failed" => Self::Failed,
            "activating" => Self::Activating,
            "deactivating" => Self::Deactivating,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitState {
    /// False if systemd has no such unit: the quadlet is new and nothing was
    /// reloaded yet, or podman rejects it.
    pub loaded: bool,
    pub active: Active,
    /// systemd's finer state, such as `running` or `start-pre`.
    pub sub: String,
}

/// More about one unit, for when it's looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Details {
    /// Whether something that is started at boot wants it. This is systemd's
    /// own conclusion, not what the file asks for.
    pub starts_at_boot: bool,
    /// Everything that starts it along with itself, such as its pod.
    pub wanted_by: Vec<String>,
    /// Why it stopped, such as `exit-code` or `timeout`. `success` otherwise.
    pub result: String,
    /// The current state since when, in microseconds since 1970.
    pub since: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Start,
    Stop,
    Restart,
}

/// What became of an [`Action`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// Shortly afterwards.
    pub state: UnitState,
    /// Why it didn't work, if it didn't. `None` too if another action took its
    /// place, such as a stop during a slow start.
    pub problem: Option<String>,
}

/// How a service has been doing since it was last started by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Run {
    /// See [`Details::result`].
    result: String,
    /// How often systemd has started it again by itself.
    restarts: u32,
    /// It's meant to do something and end.
    oneshot: bool,
}

/// `job` is systemd's word for how the job ended. `done` only means that it was
/// carried out, not that the service is well.
fn problem(action: Action, job: &str, state: &UnitState, run: &Run) -> Option<String> {
    let failed = state.active == Active::Failed || state.sub.starts_with("auto-restart");
    match (action, job) {
        (_, "canceled") | (Action::Stop, "done") => None,
        (_, "dependency") => Some("something it needs didn't start".to_string()),
        (Action::Start | Action::Restart, _) if failed => Some(match &*run.result {
            "" | "success" => "the service failed".to_string(),
            result => format!("the service failed: {result}"),
        }),
        (_, "done") if run.restarts > 0 => {
            Some("it stopped right after the start, and systemd started it again".to_string())
        }
        (_, "done") if state.active == Active::Inactive && !run.oneshot => {
            Some("it ended right after the start".to_string())
        }
        (_, "done") => None,
        (_, job) => Some(format!("systemd ended the job as: {job}")),
    }
}

/// What a unit takes up now, as far as systemd counts it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Usage {
    /// Processor time since it started.
    pub cpu: Option<Duration>,
    /// In bytes, including the files the kernel keeps in memory for it.
    pub memory: Option<u64>,
    /// Up since when, in microseconds since 1970.
    pub since: Option<u64>,
}

/// How many units to ask about at the same time.
const AT_ONCE: usize = 32;

/// Something that happened on the machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    State {
        service: ServiceName,
        active: Active,
        sub: String,
    },
    /// systemd has read its units again. Any of them can be new or gone.
    Reloaded,
}

#[derive(Debug)]
pub struct Systemd {
    bus: Bus,
    manager: ManagerProxy<'static>,
}

impl Systemd {
    pub async fn connect(transport: &Transport) -> Result<Self> {
        let bus = transport.bus().await?;
        let manager = ManagerProxy::builder(&bus.connection)
            // Nothing read here is worth keeping a copy of.
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await?;
        // Without this systemd sends no signals.
        manager.subscribe().await?;
        Ok(Self { bus, manager })
    }

    /// Waits until the connection is lost, and says why.
    pub async fn lost(&self) -> Error {
        self.bus.lost().await
    }

    /// The states of all these services, in one call. Those systemd can have no
    /// state for are left out: templates, and names it doesn't allow.
    pub async fn states(
        &self,
        services: &[ServiceName],
    ) -> Result<BTreeMap<ServiceName, UnitState>> {
        let units = self.list(services).await?;
        Ok(units
            .into_iter()
            .filter_map(|(name, _, load, active, sub, ..)| {
                let state = UnitState {
                    loaded: load == "loaded",
                    active: Active::parse(&active),
                    sub,
                };
                Some((ServiceName::parse(&name)?, state))
            })
            .collect())
    }

    async fn list(&self, services: &[ServiceName]) -> Result<Vec<ListedUnit>> {
        // A single template would make systemd refuse the whole call.
        let names: Vec<&str> = services
            .iter()
            .filter(|s| !s.base().ends_with('@'))
            .map(ServiceName::as_str)
            .collect();
        Ok(self.manager.list_units_by_names(&names).await?)
    }

    /// What those of the services that are up take up.
    pub async fn usage(&self, services: &[ServiceName]) -> Result<BTreeMap<ServiceName, Usage>> {
        let units = self.list(services).await?.into_iter();
        let up = units.filter(|unit| {
            matches!(
                Active::parse(&unit.3),
                Active::Active | Active::Reloading | Active::Deactivating
            )
        });
        let readings = up.map(async |(name, .., path, _, _, _)| {
            // One that has just gone is no reason to leave out the others.
            let usage = self.usage_of(path).await.ok()?;
            Some((ServiceName::parse(&name)?, usage))
        });
        let readings = futures_util::stream::iter(readings).buffer_unordered(AT_ONCE);
        Ok(readings.filter_map(std::future::ready).collect().await)
    }

    async fn usage_of(&self, unit: OwnedObjectPath) -> Result<Usage> {
        let properties = self.properties_at(unit).await?;
        let get = |interface, name| {
            let interface = InterfaceName::from_static_str_unchecked(interface);
            properties.get(interface, name)
        };
        let (cpu, memory, since) = tokio::try_join!(
            get(SERVICE_INTERFACE, "CPUUsageNSec"),
            get(SERVICE_INTERFACE, "MemoryCurrent"),
            get(UNIT_INTERFACE, "ActiveEnterTimestamp"),
        )?;
        // The highest number is systemd's word for not knowing.
        let known = |value| u64::try_from(value).ok().filter(|n| *n != u64::MAX);
        Ok(Usage {
            cpu: known(cpu).map(Duration::from_nanos),
            memory: known(memory),
            since: known(since).filter(|t| *t > 0),
        })
    }

    pub(crate) async fn loaded_timers(&self) -> Result<Vec<String>> {
        let units = self
            .manager
            .list_units_by_patterns(&[], &["*.timer"])
            .await?;
        let loaded = units.into_iter().filter(|unit| unit.2 == "loaded");
        Ok(loaded.map(|unit| unit.0).collect())
    }

    pub(crate) async fn timer_files(&self) -> Result<Vec<(String, String)>> {
        let files = self.manager.list_unit_files_by_patterns(&[], &["*.timer"]);
        Ok(files.await?)
    }

    pub(crate) async fn timer(&self, name: &str) -> Result<TimerUnit> {
        let path = self.manager.load_unit(name).await?;
        let properties = self.properties_at(path).await?;
        let all =
            |interface| properties.get_all(InterfaceName::from_static_str_unchecked(interface));
        let (unit, timer) = tokio::try_join!(all(UNIT_INTERFACE), all(TIMER_INTERFACE))?;
        let starts = get::<String>(&timer, "Unit").unwrap_or_default();
        let run = match ServiceName::parse(&starts) {
            Some(service) => Some(self.timer_run(&service).await?),
            None => None,
        };
        Ok(TimerUnit {
            exists: get::<String>(&unit, "LoadState").is_some_and(|state| state != "not-found"),
            description: get(&unit, "Description").unwrap_or_default(),
            state: get(&unit, "ActiveState").unwrap_or_default(),
            wanted_by: ["WantedBy", "RequiredBy"]
                .iter()
                .flat_map(|key| get::<Vec<String>>(&unit, key).unwrap_or_default())
                .collect(),
            calendar: get(&timer, "TimersCalendar").unwrap_or_default(),
            monotonic: get(&timer, "TimersMonotonic").unwrap_or_default(),
            starts,
            run,
        })
    }

    async fn timer_run(&self, service: &ServiceName) -> Result<TimerRun> {
        let (state, run) = tokio::try_join!(self.state(service), self.run(service))?;
        Ok(TimerRun {
            active: state.active,
            result: run.result,
        })
    }

    pub async fn state(&self, service: &ServiceName) -> Result<UnitState> {
        let mut states = self.states(std::slice::from_ref(service)).await?;
        states.remove(service).ok_or_else(|| Error::Unexpected {
            what: "systemd".to_string(),
            detail: format!("no state for {service}"),
        })
    }

    /// What is wrong with a service that something else started a moment ago.
    pub(crate) async fn after_start(&self, service: &ServiceName) -> Result<Option<String>> {
        let (state, run) = tokio::try_join!(self.state(service), self.run(service))?;
        Ok(problem(Action::Start, "done", &state, &run))
    }

    async fn properties(&self, service: &ServiceName) -> Result<PropertiesProxy<'_>> {
        let path = self.manager.load_unit(service.as_str()).await?;
        self.properties_at(path).await
    }

    async fn properties_at(&self, path: OwnedObjectPath) -> Result<PropertiesProxy<'_>> {
        Ok(PropertiesProxy::builder(&self.bus.connection)
            .destination("org.freedesktop.systemd1")?
            .path(path)?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await?)
    }

    async fn run(&self, service: &ServiceName) -> Result<Run> {
        let properties = self.properties(service).await?;
        let interface = InterfaceName::from_static_str_unchecked(SERVICE_INTERFACE);
        let (result, restarts, kind) = tokio::try_join!(
            properties.get(interface.clone(), "Result"),
            properties.get(interface.clone(), "NRestarts"),
            properties.get(interface, "Type"),
        )?;
        Ok(Run {
            result: String::try_from(result).unwrap_or_default(),
            restarts: u32::try_from(restarts).unwrap_or_default(),
            oneshot: String::try_from(kind).is_ok_and(|kind| kind == "oneshot"),
        })
    }

    pub async fn details(&self, service: &ServiceName) -> Result<Details> {
        let properties = self.properties(service).await?;
        let (unit, result) = tokio::try_join!(
            properties.get_all(InterfaceName::from_static_str_unchecked(UNIT_INTERFACE)),
            properties.get(
                InterfaceName::from_static_str_unchecked(SERVICE_INTERFACE),
                "Result"
            ),
        )?;
        let named = |key: &str| get::<Vec<String>>(&unit, key).unwrap_or_default();
        let wanted_by = [named("WantedBy"), named("RequiredBy")].concat();
        Ok(Details {
            starts_at_boot: wanted_by.iter().any(|t| t == "default.target"),
            wanted_by,
            result: String::try_from(result).unwrap_or_default(),
            since: get::<u64>(&unit, "StateChangeTimestamp").filter(|t| *t > 0),
        })
    }

    /// Starts, stops or restarts a service, and waits until that is over. An
    /// error means that systemd couldn't be asked, or refused. If this is
    /// dropped, systemd carries on, but nobody tidies up after it.
    pub async fn act(&self, service: &ServiceName, action: Action) -> Result<Outcome> {
        if action != Action::Stop {
            // systemd refuses to start what has failed too often. That is meant
            // for its own attempts, not for a person's. Nothing to forget is fine.
            let _ = self.manager.reset_failed_unit(service.as_str()).await;
        }
        // Listen first, so that a job that ends at once isn't missed.
        let removed = self.manager.receive_job_removed().await?;
        let name = service.as_str();
        let job = match action {
            Action::Start => self.manager.start_unit(name, "replace").await,
            Action::Stop => self.manager.stop_unit(name, "replace").await,
            Action::Restart => self.manager.restart_unit(name, "replace").await,
        }?;
        let what = || format!("waiting for {service}");
        let job = self.finished(removed, &job, what, JOB).await?;
        if action != Action::Stop && job == "done" {
            tokio::time::sleep(SETTLE).await;
        }
        let mut state = self.state(service).await?;
        let run = self.run(service).await?;
        let problem = problem(action, &job, &state, &run);
        // A container that ignores the stop signal is killed, which systemd
        // counts as a failure. The user asked for it to stop, and it did.
        if action == Action::Stop && state.active == Active::Failed {
            self.manager.reset_failed_unit(name).await?;
            state = self.state(service).await?;
        }
        Ok(Outcome { state, problem })
    }

    /// Waits until a job is over, and says how it ended. The signals are taken, because
    /// those nobody picks up would block the replies.
    async fn finished(
        &self,
        mut removed: JobRemovedStream,
        job: &OwnedObjectPath,
        what: impl Fn() -> String,
        after: Duration,
    ) -> Result<String> {
        let finished = async {
            while let Some(signal) = removed.next().await {
                let args = signal.args()?;
                if *args.job() == **job {
                    return Ok(args.result().to_string());
                }
            }
            Err(self.lost().await)
        };
        let timeout = tokio::time::timeout(after, finished);
        timeout.await.unwrap_or_else(|_| {
            Err(Error::Timeout {
                what: what(),
                after,
            })
        })
    }

    /// Runs a program as a service that exists only for this, and waits for its
    /// end. Systemd forgets it afterwards, also if it failed or took longer than
    /// allowed, so the program has to leave word of how it went.
    pub(crate) async fn run_service(
        &self,
        name: &str,
        description: &str,
        argv: &[&str],
        allowed: Duration,
    ) -> Result<()> {
        let micros = u64::try_from(allowed.as_micros()).unwrap_or(u64::MAX);
        // The program, its arguments, and whether a failure is to be ignored.
        let start = vec![(argv.first().copied().unwrap_or_default(), argv, false)];
        let properties = [
            ("Description", Value::from(description)),
            ("Type", Value::from("oneshot")),
            ("TimeoutStartUSec", Value::from(micros)),
            ("CollectMode", Value::from("inactive-or-failed")),
            ("ExecStart", Value::from(start)),
        ];
        let removed = self.manager.receive_job_removed().await?;
        let started = self
            .manager
            .start_transient_unit(name, "fail", &properties, &[]);
        let job = started.await?;
        // Systemd is the one to stop it, and then says so.
        let after = allowed + Duration::from_secs(2 * 60);
        let what = || description.to_string();
        self.finished(removed, &job, what, after).await?;
        Ok(())
    }

    /// Starts something that can take long, and doesn't wait for it.
    pub(crate) async fn start_only(&self, name: &str) -> Result<()> {
        self.manager.start_unit(name, "replace").await?;
        Ok(())
    }

    /// Makes systemd read its units again, which runs podman's generator.
    /// Needed after any change to a quadlet.
    pub async fn reload(&self) -> Result<()> {
        Ok(self.manager.reload().await?)
    }

    /// The variables a quadlet's `${NAME}` can use.
    pub async fn environment(&self) -> Result<BTreeMap<String, String>> {
        let entries = self.manager.environment().await?;
        Ok(entries
            .iter()
            .map(|e| e.split_once('=').unwrap_or((e, "")))
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect())
    }

    /// Forgets the value a program has set, but not one from a file.
    pub async fn unset_variable(&self, name: &str) -> Result<()> {
        Ok(self.manager.unset_environment(&[name]).await?)
    }

    /// Everything that changes from now on. Read the states after calling
    /// this, not before, or a change in between is lost.
    pub async fn changes(&self) -> Result<Changes> {
        let rule = |interface: &'static str, member: &'static str| {
            MatchRule::builder()
                .msg_type(message::Type::Signal)
                .sender("org.freedesktop.systemd1")?
                .interface(interface)?
                .member(member)
        };
        let units = rule("org.freedesktop.DBus.Properties", "PropertiesChanged")?
            .path_namespace(UNIT_PATH)?
            .arg(0, UNIT_INTERFACE)?
            .build();
        let reloads = rule("org.freedesktop.systemd1.Manager", "Reloading")?.build();
        let connection = &self.bus.connection;
        let units = MessageStream::for_match_rule(units, connection, None).await?;
        let reloads = MessageStream::for_match_rule(reloads, connection, None).await?;

        // Signals nobody picks up block every reply on the same connection. So
        // a task takes them at once, however busy the receiver is.
        let (send, receive) = mpsc::unbounded_channel();
        let mut signals = futures_util::stream::select(units, reloads);
        let task = tokio::spawn(async move {
            while let Some(Ok(signal)) = signals.next().await {
                if let Some(change) = read_change(&signal)
                    && send.send(change).is_err()
                {
                    break;
                }
            }
        });
        Ok(Changes { receive, task })
    }
}

/// See [`Systemd::changes`].
#[derive(Debug)]
pub struct Changes {
    receive: mpsc::UnboundedReceiver<Change>,
    task: JoinHandle<()>,
}

impl Changes {
    /// The next change. `None` when the connection is lost. Safe to use in
    /// `select!`.
    pub async fn next(&mut self) -> Option<Change> {
        self.receive.recv().await
    }

    /// The next change, if there already is one.
    pub fn next_ready(&mut self) -> Option<Change> {
        self.receive.try_recv().ok()
    }
}

impl Drop for Changes {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn read_change(signal: &Message) -> Option<Change> {
    let header = signal.header();
    if header.member()?.as_str() == "Reloading" {
        // Sent with true at the start and false at the end.
        let starting: bool = signal.body().deserialize().ok()?;
        return (!starting).then_some(Change::Reloaded);
    }
    let service = ServiceName::parse(&unit_name(header.path()?.as_str())?)?;
    let body = signal.body();
    let (_, changed, _): (String, HashMap<String, OwnedValue>, Vec<String>) =
        body.deserialize().ok()?;
    Some(Change::State {
        service,
        active: Active::parse(&get::<String>(&changed, "ActiveState")?),
        sub: get(&changed, "SubState")?,
    })
}

fn get<T: TryFrom<OwnedValue>>(properties: &HashMap<String, OwnedValue>, key: &str) -> Option<T> {
    T::try_from(properties.get(key)?.try_clone().ok()?).ok()
}

/// The unit an object path stands for: systemd writes every byte that isn't a
/// letter or digit as `_` and two hex digits.
fn unit_name(path: &str) -> Option<String> {
    let mut rest = path.strip_prefix(UNIT_PATH)?.strip_prefix('/')?;
    let mut name = Vec::with_capacity(rest.len());
    while let Some((plain, escaped)) = rest.split_once('_') {
        name.extend_from_slice(plain.as_bytes());
        name.push(u8::from_str_radix(escaped.get(..2)?, 16).ok()?);
        rest = &escaped[2..];
    }
    name.extend_from_slice(rest.as_bytes());
    String::from_utf8(name).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn done_does_not_mean_well() {
        let state = |active, sub: &str| UnitState {
            loaded: true,
            active,
            sub: sub.to_string(),
        };
        let run = |result: &str, restarts, oneshot| Run {
            result: result.to_string(),
            restarts,
            oneshot,
        };
        let running = state(Active::Active, "running");
        let stopped = state(Active::Inactive, "dead");
        let failed = state(Active::Failed, "failed");
        let waiting = state(Active::Activating, "auto-restart");
        let well = run("success", 0, false);
        let bad = run("exit-code", 0, false);
        let task = run("success", 0, true);
        let again = run("success", 1, false);
        let start = |job, state, run| problem(Action::Start, job, state, run);

        assert_eq!(start("done", &running, &well), None);
        assert_eq!(start("done", &stopped, &task), None);
        assert_eq!(start("canceled", &stopped, &well), None);
        let why = Some("the service failed: exit-code".to_string());
        assert_eq!(start("failed", &failed, &bad), why);
        assert_eq!(start("done", &failed, &bad), why);
        assert_eq!(start("done", &waiting, &bad), why);
        assert!(start("done", &running, &again).is_some());
        assert!(start("done", &stopped, &well).is_some());
        assert!(start("dependency", &stopped, &well).is_some());

        // Killed, because it ignored the stop signal.
        assert_eq!(problem(Action::Stop, "done", &failed, &bad), None);
        assert!(problem(Action::Stop, "timeout", &running, &well).is_some());
    }

    #[test]
    fn unit_names_from_paths() {
        let name = |s: &str| unit_name(&format!("{UNIT_PATH}/{s}"));
        assert_eq!(name("web_2eservice").as_deref(), Some("web.service"));
        assert_eq!(
            name("my_2dapp_40a_2eservice").as_deref(),
            Some("my-app@a.service")
        );
        assert_eq!(name("caf_c3_a9_2eservice").as_deref(), Some("café.service"));
        assert_eq!(name("broken_2"), None);
        assert_eq!(unit_name("/org/freedesktop/systemd1"), None);
    }
}
