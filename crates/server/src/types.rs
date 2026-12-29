//! What goes to the browser and comes from it, as JSON.
//!
//! `web/src/api/types.ts` is generated from this file, by the test below.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use host::alerts::{self, TargetKind};
use host::backups::{BackupError, Step};
use host::files::Revision;
use host::journal;
use host::model::{self, LinkState, LiveUnit, Snapshot};
use host::syncs::folder_of;
use host::systemd::{self, Active};
use host::timers::{self, Since, When};
use host::updates::{self, Done};
use host::{Error, SshProblem};
use quadlet::ports::{Source, UnitPort, Why};
use quadlet::version;
use quadlet::{FileName, QuadletFile, UnitKind, env, refs};
use serde::{Deserialize, Serialize};
#[cfg(test)]
use ts_rs::TS;

use crate::MachineId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub(crate) enum ErrorCode {
    NotLoggedIn,
    WrongPassword,
    TooManyAttempts,
    BadRequest,
    NoCsrfHeader,
    NotFound,
    /// The machine is, so nothing was tried.
    Offline,
    /// The machine couldn't do it, or refused.
    Machine,
    /// It was done, but the unit isn't well.
    UnitFailed,
    /// The file isn't the one that was edited any more. `details` is a
    /// [`Conflict`].
    Conflict,
    /// Git couldn't do it, or the server with the repository refused. Nothing has changed.
    Git,
    /// Podman couldn't read the text, so it wasn't written.
    Unreadable,
    /// The file is changed, but systemd couldn't read its units again.
    NotReloaded,
    /// There is one of that name, or something else makes that service.
    Exists,
    /// Other quadlets need it, so it wasn't removed.
    InUse,
    Internal,
}

/// The body of every answer that isn't a success.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(rename = "ApiError"))]
pub(crate) struct ErrorBody {
    pub code: ErrorCode,
    /// For people.
    pub message: String,
    /// What it holds depends on the code.
    #[cfg_attr(test, ts(type = "unknown"))]
    pub details: Option<serde_json::Value>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Login {
    pub password: String,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct ActionRequest {
    pub action: Action,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub(crate) enum Action {
    Start,
    Stop,
    Restart,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct ActionsRequest {
    pub action: Action,
    pub units: Vec<UnitName>,
}

/// Which unit.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct UnitName {
    pub machine: String,
    pub file: String,
}

/// One message of `POST /api/actions`: how it went for one of the units.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct ActionResult {
    pub unit: UnitName,
    /// Null if it worked.
    pub problem: Option<ErrorBody>,
}

/// What systemd says about one unit, for whoever looks at it.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(rename_all = "camelCase"))]
pub(crate) struct UnitLook {
    pub at_boot: AtBoot,
    /// It's in its state since then, in milliseconds since 1970.
    pub since: Option<u64>,
    /// Why it failed, such as `exit-code`. Null if it didn't.
    pub result: Option<String>,
    /// The last line of its own in the log, if it failed.
    pub said: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub(crate) enum AtBoot {
    Yes,
    No,
    /// Its pod starts it.
    WithPod,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct SetAtBoot {
    pub on: bool,
}

/// The service that podman made of a quadlet.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Generated {
    /// Each file it's made of, below its path. Null if systemd has no such service.
    pub text: Option<String>,
    /// What podman says about the quadlet then.
    pub said: Vec<String>,
}

/// Something that happened on a machine.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Happened {
    /// In milliseconds since 1970. The last time, if it was several.
    pub at: u64,
    pub what: Happening,
    /// The quadlet, or the folder that was synced.
    pub name: String,
    pub times: u32,
    /// Whether it was started again after it had failed.
    pub again: bool,
    /// Why it failed, the image it was updated to, or the first line of a commit.
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub(crate) enum Happening {
    Started,
    Stopped,
    Restarted,
    /// It did its work and ended.
    Finished,
    Failed,
    /// Podman gave it a new image.
    Updated,
    /// Podman did, and then went back to the old one.
    WentBack,
    /// A commit arrived.
    Synced,
}

/// Containers to get the newest build of their image for.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct RenewRequest {
    pub units: Vec<UnitName>,
}

/// How far one of them is.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct RenewEvent {
    pub machine: String,
    pub file: String,
    pub step: RenewStep,
    /// Why it didn't get any further. Nothing more comes about it then.
    pub problem: Option<ErrorBody>,
}

/// The first two are on the way, the others are how it ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub(crate) enum RenewStep {
    Downloading,
    Restarting,
    /// It runs the new image.
    Updated,
    /// There is a new image, which it gets when it starts the next time.
    Ready,
    NothingNew,
}

/// How sooth itself is set up.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(rename_all = "camelCase"))]
pub(crate) struct Settings {
    pub version: String,
    /// Its `config.toml`.
    pub config: String,
    /// Where it listens.
    pub address: String,
    /// This machine's quadlet folder, if it isn't the usual one.
    pub quadlets: Option<String>,
    /// How long a login lasts without being used, in seconds.
    pub idle: u64,
    /// Whether browsers send the login over HTTPS only.
    pub secure: bool,
    /// For so many hours sooth goes by what a registry has said.
    pub check_hours: u64,
    pub author: Author,
    /// Whether `author` is sooth's own setting, and not that of git.
    pub own_author: bool,
}

/// What sooth 1 went by on a machine and nothing does now, until someone sets it up again.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct FromV1 {
    pub ports: Vec<OldPort>,
    pub syncs: Vec<OldSync>,
}

/// A port that a container was said to answer on.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct OldPort {
    pub file: String,
    /// Such as `80/tcp`.
    pub port: String,
}

/// A folder that sooth 1 brought up to date from git.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct OldSync {
    pub folder: String,
    pub remote: String,
    pub branch: Option<String>,
}

/// Who commits are made as.
#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Author {
    pub name: String,
    pub email: String,
}

/// Null is what git has.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct SetAuthor {
    pub author: Option<Author>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct SetChecks {
    pub hours: u64,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct SetPassword {
    /// The one it is now.
    pub old: String,
    pub new: String,
}

/// What the units that were asked about take up now. Those that aren't up are
/// left out.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Usage {
    /// When it was read, in milliseconds. Only good for comparing with another.
    pub at: u64,
    pub units: Vec<UnitUsage>,
}

/// Null is what systemd doesn't count.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct UnitUsage {
    pub file: String,
    /// Processor time since it started, in microseconds.
    pub cpu: Option<u64>,
    /// In bytes.
    pub memory: Option<u64>,
    /// Up since when, in milliseconds since 1970.
    pub since: Option<u64>,
}

/// Where to connect, in the form `ssh` takes.
#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct SshAddress {
    pub ssh: String,
}

/// What came of trying to connect to a machine.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(tag = "result", rename_all = "camelCase")]
pub(crate) enum Tested {
    Works {
        facts: Facts,
        /// How many are there already.
        quadlets: usize,
    },
    Failed {
        problem: LinkProblem,
        message: String,
    },
}

/// The key a machine shows. For people to compare with the one it has.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct HostKey {
    /// Such as `ED25519`.
    pub kind: String,
    /// `SHA256:…`.
    pub fingerprint: String,
}

/// The one that was compared. Another one is refused.
#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct TrustKey {
    pub ssh: String,
    pub fingerprint: String,
}

/// A machine to look after from now on.
#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct AddMachine {
    pub name: String,
    pub ssh: String,
}

/// One message of `GET /api/events`. The first is a snapshot. So is the first
/// after a machine was added or removed, and after connecting again.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum Event {
    Snapshot { machines: Vec<Machine> },
    Update(Box<Update>),
}

/// All that is known about a machine.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Machine {
    #[cfg_attr(test, ts(type = "string"))]
    pub id: MachineId,
    /// What to give `ssh` to get there. Null for the one sooth runs on.
    pub ssh: Option<String>,
    /// Goes up with each change.
    pub rev: u64,
    pub link: Link,
    /// Null until the machine was reached once.
    pub facts: Option<Facts>,
    pub units: Vec<Unit>,
    pub folder: Folder,
    /// Null until podman has said what there is.
    pub supplies: Option<Supplies>,
}

/// What has changed on a machine. What is missing is as it was.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
#[cfg_attr(test, ts(optional_fields))]
pub(crate) struct Update {
    #[cfg_attr(test, ts(type = "string"))]
    pub machine: MachineId,
    /// The `rev` this has to be added to.
    pub since: u64,
    pub rev: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<Link>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub facts: Option<Facts>,
    /// New ones and changed ones, each complete.
    pub units: Vec<Unit>,
    /// The files of those that are gone.
    pub removed: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<Folder>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supplies: Option<Supplies>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(tag = "state", rename_all = "camelCase")]
pub(crate) enum Link {
    Connecting,
    Online,
    Offline {
        /// Milliseconds since 1970.
        since: u64,
        problem: LinkProblem,
        message: String,
    },
}

/// Why a machine is offline, where that decides what the user can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub(crate) enum LinkProblem {
    UnknownKey,
    ChangedKey,
    LoginRefused,
    Unreachable,
    /// A program sooth needs isn't installed there.
    MissingProgram,
    Other,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Facts {
    pub hostname: String,
    pub user: String,
    pub system: String,
    /// Null if it isn't installed. The same for systemd.
    pub podman: Option<String>,
    pub systemd: Option<String>,
    /// Whether podman's part that reads quadlets is there.
    pub generator: bool,
    /// Whether services run while nobody is logged in.
    pub linger: bool,
    pub selinux: bool,
}

/// What the quadlet folder has besides quadlets.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Folder {
    pub folders: Vec<String>,
    /// Those with nothing in them at all.
    pub empty: Vec<String>,
    #[serde(rename = "dropIns")]
    pub drop_ins: Vec<String>,
    /// Files that aren't text, so nobody can read them.
    #[serde(rename = "notText")]
    pub not_text: Vec<String>,
    /// Quadlets podman ignores: another folder has one of that name.
    pub ignored: Vec<String>,
}

/// What quadlets get from the machine besides their files.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Supplies {
    pub secrets: Vec<Secret>,
    /// Those with a name. Podman makes others for one container only, and removes them
    /// with it.
    pub volumes: Vec<Volume>,
    /// Why nobody knows which of these there are, or only which there were.
    pub problem: Option<String>,
    /// The registries podman can log in to.
    pub logins: Vec<SavedLogin>,
    /// Those someone has set for this user, and others that quadlets use.
    pub variables: Vec<Variable>,
}

/// A podman secret. Its value is only sent when asked for.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Secret {
    pub name: String,
    /// When it got its value, in the form of RFC 3339.
    pub changed: String,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Volume {
    pub name: String,
    pub driver: String,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct SavedLogin {
    pub registry: String,
    /// Null if podman can't say.
    pub user: Option<String>,
    /// Whether the login podman uses is gone after a restart.
    pub session: bool,
    /// Whether there is one that isn't. With `session` too, it's another one.
    pub saved: bool,
}

/// Something quadlets can use as `${NAME}`.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Variable {
    pub name: String,
    /// What services get. Null if systemd hasn't read the file yet.
    pub value: Option<String>,
    /// The file in `environment.d` that sets it. Null if it comes from
    /// somewhere else.
    pub file: Option<String>,
    /// Whether that is the one sooth writes. It changes no others.
    pub ours: bool,
}

/// A quadlet. Its text isn't part of it: that can hold passwords, and is only
/// sent when asked for.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Unit {
    /// Unique on its machine.
    pub file: String,
    /// Empty for the quadlet folder itself.
    pub folder: String,
    pub kind: Kind,
    pub service: String,
    /// What `Image=` says, which can be another quadlet's file.
    pub image: Option<String>,
    /// The image a container runs, as podman knows it.
    pub runs: Option<String>,
    /// The file with the line that says so: its own, or that of its `.image`. Null if
    /// there is none, as for an image that is built on the machine.
    #[serde(rename = "imageFrom")]
    pub image_from: Option<String>,
    /// Which new images podman may put in its place by itself.
    #[serde(rename = "autoUpdate")]
    pub auto_update: Option<AutoUpdate>,
    /// The file of the pod it's in. It may not exist.
    pub pod: Option<String>,
    /// Where it can be reached.
    pub ports: Vec<Port>,
    /// Whether it shares the machine's network. Then only `ExposeHostPort=` says
    /// which ports it has.
    #[serde(rename = "onHostNetwork")]
    pub on_host_network: bool,
    /// The drop-ins that apply to it, in the order podman adds them.
    #[serde(rename = "dropIns")]
    pub drop_ins: Vec<String>,
    /// The podman secrets it gets.
    pub secrets: Vec<String>,
    /// The variables of the machine it uses.
    pub variables: Vec<String>,
    /// Those of them that are empty if the machine doesn't have them.
    #[serde(rename = "neededVariables")]
    pub needed_variables: Vec<String>,
    /// The volumes it uses, as podman calls them. For a `.volume` the one it makes.
    pub volumes: Vec<String>,
    /// The folder it brings up to date from git, if that is what it's for.
    pub syncs: Option<String>,
    /// Null if systemd can't say, as for a template.
    pub state: Option<UnitState>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Port {
    /// On the machine: a number or a range. Null if podman picks one.
    pub host: Option<String>,
    /// The only address of the machine it's open on. Null for all.
    pub address: Option<String>,
    /// Inside the container.
    pub container: String,
    pub protocol: String,
    /// The quadlet that opens it: the unit itself or its pod.
    pub by: String,
    /// Whether that is because it shares the machine's network.
    #[serde(rename = "hostNetwork")]
    pub host_network: bool,
    /// The containers in the pod that answer. Empty if nobody knows, and
    /// without a pod.
    pub answering: Vec<Answering>,
    /// Other quadlets that want the same port.
    pub clashes: Vec<String>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Answering {
    pub file: String,
    /// Whether its quadlet says so. Otherwise it's its image.
    pub declared: bool,
}

/// `80`, `53/udp` or `5000-5010/tcp`, and whether this container answers on it.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Answers {
    pub port: String,
    pub answers: bool,
}

/// A quadlet and what it could be. Nothing is written.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Suggestion {
    pub text: String,
    pub hash: String,
    pub suggested: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub(crate) enum AutoUpdate {
    /// Those of the registry.
    Registry,
    /// Only those that are on the machine already.
    Local,
}

impl From<quadlet::AutoUpdate> for AutoUpdate {
    fn from(policy: quadlet::AutoUpdate) -> Self {
        match policy {
            quadlet::AutoUpdate::Registry => Self::Registry,
            quadlet::AutoUpdate::Local => Self::Local,
        }
    }
}

/// What is known about new images on a machine. All times are in milliseconds since
/// 1970.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, ts(rename_all = "camelCase"))]
pub(crate) struct ImageUpdates {
    /// Podman's own timer. Null if podman came without it.
    pub timer: Option<Timer>,
    /// Whether podman is at it now.
    pub running: bool,
    /// Null if there is nothing about it in the log.
    pub last: Option<UpdateRun>,
    /// Why the log can't be read.
    pub log_problem: Option<String>,
    /// Whether the registries are being asked. Then the rest is what is known so far.
    pub checking: bool,
    /// When podman was last asked what is waiting.
    pub checked: Option<u64>,
    /// What the next run would do.
    pub waiting: Vec<ImageUpdate>,
    /// What podman said about it, if some of it didn't work.
    pub problem: Option<String>,
    /// Those of the containers with a version in their tag, as far as they are known.
    pub tags: Vec<ContainerTag>,
    /// All containers.
    pub images: Vec<ContainerImage>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct UpdateRun {
    pub at: u64,
    pub updates: Vec<ImageUpdate>,
    pub problem: Option<String>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct ImageUpdate {
    pub service: String,
    /// Null if it isn't one of the quadlets.
    pub file: Option<String>,
    pub image: String,
    pub done: UpdateDone,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub(crate) enum UpdateDone {
    /// There was nothing new.
    Nothing,
    Waiting,
    Updated,
    /// The new image didn't start, so the old one runs again.
    RolledBack,
    Failed,
}

impl ImageUpdate {
    pub(crate) fn new(update: &updates::Update, snapshot: &Snapshot) -> Self {
        let mut units = snapshot.units.values();
        let live = units.find(|live| live.service.as_str() == update.service);
        Self {
            service: update.service.clone(),
            file: live.map(|live| live.unit.name.to_string()),
            image: update.image.clone(),
            done: match update.done {
                Done::Nothing => UpdateDone::Nothing,
                Done::Waiting => UpdateDone::Waiting,
                Done::Updated => UpdateDone::Updated,
                Done::RolledBack => UpdateDone::RolledBack,
                Done::Failed => UpdateDone::Failed,
            },
        }
    }
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct ContainerTag {
    pub file: String,
    /// The image without its tag: `docker.io/library/postgres`.
    pub image: String,
    /// Whether the tag moves on to new versions, as `16` does to each 16.x.
    pub moves: bool,
    /// Tags that do, which it could have instead. The narrowest comes first.
    pub follow: Vec<Series>,
    /// Later versions, which it only gets if someone changes the tag. The latest comes
    /// first, with the best tag for it before others.
    pub upgrades: Vec<Upgrade>,
    /// Why the registry's tags aren't known.
    pub problem: Option<String>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Series {
    pub tag: String,
    /// The newest version it covers.
    pub newest: String,
}

impl From<version::Series> for Series {
    fn from(version::Series { tag, newest }: version::Series) -> Self {
        Self { tag, newest }
    }
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Upgrade {
    pub tag: String,
    /// The version that is now: the tag itself, unless it moves on.
    pub newest: String,
    pub moves: bool,
}

impl From<version::Upgrade> for Upgrade {
    fn from(from: version::Upgrade) -> Self {
        let version::Upgrade { tag, newest, moves } = from;
        Self { tag, newest, moves }
    }
}

/// What a container has now, which can be older than its tag.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct ContainerImage {
    pub file: String,
    /// Null if it isn't running, or if that can't be told for sure.
    pub version: Option<String>,
    pub page: Option<ImagePage>,
    /// Null if it isn't running, and the quadlet has no check.
    pub health: Option<HealthCheck>,
}

/// Where to read about an image.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct ImagePage {
    pub url: String,
    /// Whether it lists what is new in each version.
    pub releases: bool,
}

/// Whether podman notices that an app starts but doesn't work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub(crate) enum HealthCheck {
    /// There is no health check.
    None,
    /// There is one, but it has started even if that fails.
    Ignored,
    /// It counts as started only once it works.
    Waits,
}

/// A machine's backups of volumes.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Backups {
    /// Its full path.
    pub folder: String,
    /// Whether someone has chosen it.
    pub chosen: bool,
    /// Why nobody knows which there are.
    pub problem: Option<String>,
    /// In bytes, on the disk that has the folder.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub free: Option<u64>,
    /// Whether one is being made or restored right now.
    pub running: bool,
    /// The newest first.
    pub files: Vec<Backup>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Backup {
    pub file: String,
    pub volume: String,
    /// In milliseconds since 1970.
    #[cfg_attr(test, ts(type = "number"))]
    pub at: u64,
    /// In bytes.
    #[cfg_attr(test, ts(type = "number"))]
    pub size: u64,
}

impl From<host::backups::Backup> for Backup {
    fn from(backup: host::backups::Backup) -> Self {
        Self {
            file: backup.file,
            volume: backup.volume,
            at: backup.at * 1000,
            size: backup.size,
        }
    }
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct BackUp {
    pub volumes: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Restore {
    /// Its name says which volume it's for.
    pub file: String,
    /// Whether to back up what is in the volume now.
    pub first: bool,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct BackupFile {
    pub file: String,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct BackupFolder {
    /// Null for the usual one.
    pub folder: Option<String>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct VolumeSize {
    /// In bytes. Null for one that is only there while something uses it, such as a
    /// network drive.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub size: Option<u64>,
}

/// How far it is. The last one is [`BackupStep::Done`], also if it didn't work.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct BackupEvent {
    pub step: BackupStep,
    /// The one that is copied or restored.
    pub volume: Option<String>,
    /// Those that were made, in the end.
    pub files: Vec<String>,
    pub problem: Option<ErrorBody>,
    /// How things are if there is a problem.
    pub after: Option<AfterProblem>,
}

impl BackupEvent {
    pub(crate) fn at(step: BackupStep) -> Self {
        Self {
            step,
            volume: None,
            files: Vec::new(),
            problem: None,
            after: None,
        }
    }
}

/// `None` while it waits.
impl From<Option<Step>> for BackupEvent {
    fn from(step: Option<Step>) -> Self {
        let (step, volume) = match step {
            None => (BackupStep::Waiting, None),
            Some(Step::Checking) => (BackupStep::Checking, None),
            Some(Step::Stopping) => (BackupStep::Stopping, None),
            Some(Step::Copying(volume)) => (BackupStep::Copying, Some(volume)),
            Some(Step::Restoring(volume)) => (BackupStep::Restoring, Some(volume)),
            Some(Step::Starting) => (BackupStep::Starting, None),
        };
        Self {
            volume,
            ..Self::at(step)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub(crate) enum BackupStep {
    /// For another one on this machine.
    Waiting,
    /// Until this is over nothing has happened.
    Checking,
    /// Those that use the volumes.
    Stopping,
    Copying,
    Restoring,
    /// Those that were stopped.
    Starting,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub(crate) enum AfterProblem {
    /// The volumes are, and who was stopped was started again.
    AsBefore,
    /// The volume was emptied, and nobody knows what is in it. Who uses it stays stopped.
    NotWhole,
    /// It's done, but not all are up again.
    NotStarted,
    /// It goes on, but nobody hears about it.
    Unknown,
}

impl From<&BackupError> for AfterProblem {
    fn from(error: &BackupError) -> Self {
        match error {
            BackupError::Other(_) | BackupError::Refused(_) => Self::AsBefore,
            BackupError::NotWhole(_) => Self::NotWhole,
            BackupError::NotStarted(_) => Self::NotStarted,
            BackupError::Lost(_) => Self::Unknown,
        }
    }
}

/// Containers to switch to another version.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct SwitchRequest {
    pub switches: Vec<Switch>,
}

/// If the tag is in an `.image`, this is for all who use that.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Switch {
    pub machine: String,
    /// The container's.
    pub file: String,
    pub tag: String,
    /// From the [`UpdateSuggestion`] that was looked at.
    pub hash: String,
    /// The volumes to back up before. If that doesn't work it isn't switched.
    pub backup: Vec<String>,
}

/// How far one of them is.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct SwitchEvent {
    pub machine: String,
    pub file: String,
    pub step: SwitchStep,
    /// Why it didn't get any further. Nothing more comes about it then.
    pub problem: Option<ErrorBody>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub(crate) enum SwitchStep {
    /// Until this is over nothing is changed.
    Downloading,
    /// Who uses the volumes is stopped meanwhile. Here too nothing is changed yet.
    BackingUp,
    Saving,
    /// Only those that were up, or had failed.
    Restarting,
    Done,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct SeriesCheck {
    pub newest: String,
    /// Whether both are the same image now. If not, nobody may look after the series.
    pub same: bool,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct SetUpdateTimer {
    pub on: bool,
}

/// What is null stays as it is.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct WantedUpdates {
    pub tag: Option<String>,
    pub auto: Option<bool>,
    /// Whether podman should wait for the health check.
    #[serde(default)]
    pub wait: bool,
}

/// Like [`Suggestion`], but for this file, which can be that of an `.image`.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct UpdateSuggestion {
    pub file: String,
    pub text: String,
    pub hash: String,
    pub suggested: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub(crate) enum Kind {
    Container,
    Volume,
    Network,
    Pod,
    Kube,
    Build,
    Image,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct UnitState {
    /// False if systemd has no such service: podman rejects the file, or
    /// systemd hasn't been told about it yet.
    pub loaded: bool,
    pub active: ActiveState,
    /// systemd's finer state, such as `running`.
    pub sub: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub(crate) enum ActiveState {
    Active,
    Reloading,
    Inactive,
    Failed,
    Activating,
    Deactivating,
    Other,
}

/// More about a quadlet, for whoever is looking at it.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct UnitDetails {
    #[serde(flatten)]
    pub file: FileText,
    /// Files of the quadlets it refers to, as far as they exist.
    pub uses: Vec<String>,
    /// Files of the quadlets that refer to it.
    #[serde(rename = "usedBy")]
    pub used_by: Vec<String>,
    /// Those that apply to it, in the order podman adds them.
    #[serde(rename = "dropIns")]
    pub drop_ins: Vec<DropIn>,
    /// Files beside it that are only about it: its own drop-ins, and env files
    /// nothing else uses. They move with it.
    pub own: Vec<String>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct DropIn {
    pub path: String,
    #[serde(flatten)]
    pub file: FileText,
    /// Whether it's in a folder that is also about other quadlets.
    pub shared: bool,
}

/// A drop-in for many quadlets of a machine.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct MachineDefault {
    pub path: String,
    #[serde(flatten)]
    pub file: FileText,
    pub kind: Kind,
    /// It's for those whose names begin with this. Empty if it's for all.
    pub beginning: String,
}

/// Something systemd starts by the clock.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Timer {
    /// With `.timer`.
    pub name: String,
    pub description: String,
    /// Any of them starts it.
    #[serde(rename = "waitsFor")]
    pub waits_for: Vec<TimerWhen>,
    /// The unit it starts, mostly a service.
    pub starts: String,
    /// The timer's own state. If it isn't active it starts nothing.
    pub active: ActiveState,
    /// Whether it's active again after the machine has restarted.
    #[serde(rename = "startsAtBoot")]
    pub starts_at_boot: bool,
    /// In milliseconds since 1970, as is `last`. Null if nothing is planned, for
    /// example while what it starts still runs.
    pub next: Option<u64>,
    pub last: Option<u64>,
    /// Null if it doesn't start a service.
    pub run: Option<TimerRun>,
}

/// The last run of what a timer starts, whoever has started it.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct TimerRun {
    pub active: ActiveState,
    /// `success`, also if it hasn't run since the machine was started. Otherwise
    /// what went wrong, such as `exit-code`.
    pub result: String,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(tag = "what", rename_all = "camelCase")]
pub(crate) enum TimerWhen {
    /// In systemd's full form, such as `*-*-* 00:00:00`, in the machine's time.
    Calendar { at: String },
    /// So many seconds after something.
    After { seconds: u64, since: TimerSince },
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub(crate) enum TimerSince {
    TimerStarted,
    Boot,
    /// The user's systemd was started.
    Login,
    /// The last run.
    Began,
    /// The last run.
    Ended,
}

impl From<timers::Timer> for Timer {
    fn from(timer: timers::Timer) -> Self {
        let when = |when| match when {
            When::Calendar(at) => TimerWhen::Calendar { at },
            When::After(time, since) => TimerWhen::After {
                seconds: time.as_secs(),
                since: match since {
                    Since::TimerStarted => TimerSince::TimerStarted,
                    Since::Boot => TimerSince::Boot,
                    Since::Login => TimerSince::Login,
                    Since::Began => TimerSince::Began,
                    Since::Ended => TimerSince::Ended,
                },
            },
        };
        Self {
            name: timer.name,
            description: timer.description,
            waits_for: timer.waits_for.into_iter().map(when).collect(),
            starts: timer.starts,
            active: timer.active.into(),
            starts_at_boot: timer.starts_at_boot,
            next: timer.next.map(|t| t / 1000),
            last: timer.last.map(|t| t / 1000),
            run: timer.run.map(|run| TimerRun {
                active: run.active.into(),
                result: run.result,
            }),
        }
    }
}

/// A folder that a machine brings up to date from git.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct GitSync {
    /// The quadlet that does it.
    pub file: String,
    /// The folder in the quadlet folder.
    pub folder: String,
    pub remote: String,
    pub branch: String,
    /// The folder in the repository. Empty for all of it.
    pub path: String,
    /// The podman secret with the key or the token.
    pub secret: Option<String>,
    /// Null if nothing starts it by the clock.
    pub timer: Option<Timer>,
    /// The one whose files are in place. Null before the first time.
    pub commit: Option<GitCommit>,
    /// When the server has last said what it has, in milliseconds since 1970.
    pub asked: Option<u64>,
    /// What nothing has solved so far, the latest first. There can be two, because
    /// the server can be away while a commit is known to be bad.
    pub failures: Vec<SyncFailure>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct GitCommit {
    pub id: String,
    /// The first line of its message.
    pub subject: String,
    /// In milliseconds since 1970: when it was made, and since when it's in place.
    pub time: u64,
    pub since: u64,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct SyncFailure {
    pub step: SyncStep,
    /// Null if it's about none in particular.
    pub commit: Option<String>,
    /// In the words of whoever refused.
    pub reason: String,
    pub since: u64,
    /// Whether the next run tries again. Otherwise only another commit helps, or
    /// someone who asks for it.
    pub again: bool,
    /// The files that were changed on the machine, if that is why.
    pub edited: Vec<String>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub(crate) enum SyncStep {
    /// Something on the machine is in the way.
    Prepare,
    Fetch,
    Check,
    Pull,
    Stop,
    Update,
    Load,
    Start,
}

/// The answer to a change that was committed and pushed. Whether the machine has it is
/// asked with `GET /api/machines/{machine}/syncs/{file}/commits/{commit}`.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Committed {
    pub commit: String,
    /// Where it goes now. The first one is where it was made.
    pub targets: Vec<GitTarget>,
}

/// A folder that comes from git, on one of the machines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct GitTarget {
    pub machine: String,
    /// The quadlet of its sync.
    pub sync: String,
    pub folder: String,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Brought {
    /// Null if the machine has the commit, and all is well.
    pub failure: Option<SyncFailure>,
    /// Whether it doesn't have it yet, because its folder is synced only if someone asks.
    pub waits: bool,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct LookInGit {
    /// In the quadlet folder.
    pub path: String,
    /// It's to be deleted or moved. If it's a link that's only about the link, so who
    /// else has what it leads to doesn't matter.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub removing: Option<bool>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct InGit {
    /// Whether the repository could be read. If not, nothing is known of the file.
    pub reached: bool,
    /// Null if it isn't in the repository.
    pub file: Option<FileText>,
    /// Why sooth can't push, or can't even read.
    pub problem: Option<String>,
    /// Where else a change of this file goes, as far as sooth has seen the machines.
    pub shared: Vec<GitTarget>,
}

/// A commit that changed a file.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct GitChange {
    pub id: String,
    /// In milliseconds since 1970.
    pub time: u64,
    pub author: String,
    pub subject: String,
    /// The file before and after. Null if there was none.
    pub before: Option<String>,
    pub after: Option<String>,
    /// Whether the machine has it. Null if nobody knows.
    pub there: Option<bool>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct LocalEdits {
    pub files: Vec<LocalEdit>,
    /// Where else they go if they are committed.
    pub shared: Vec<GitTarget>,
}

/// A file of the repository that was changed on the machine.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct LocalEdit {
    /// In the repository.
    pub path: String,
    /// Of what is on the machine. Null if there is nothing any more, or no text.
    pub hash: Option<String>,
    /// If it isn't, sooth can neither show nor commit it.
    pub is_text: bool,
    /// As it was committed, and as it is on the machine. Null if there is no file.
    pub before: Option<String>,
    pub after: Option<String>,
    /// Whether the repository has another version by now.
    pub newer: bool,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct EditSeen {
    pub path: String,
    pub hash: Option<String>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct SettleEdits {
    /// All of them, as they were looked at.
    pub files: Vec<EditSeen>,
    /// Commits them. Without one they are discarded.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub message: Option<String>,
}

/// How sooth gets to a repository.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct GitAccess {
    pub remote: String,
    pub by_ssh: bool,
    /// Of the key that sooth has just for this one. Without a key and a token it goes by
    /// what git does for the user that sooth runs as.
    pub public_key: Option<String>,
    pub token: bool,
    /// Why it can't push there, if it can't.
    pub problem: Option<String>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(tag = "login", rename_all = "camelCase")]
pub(crate) enum SetGitAccess {
    /// What git does for the user that sooth runs as.
    Users,
    /// A key of its own, made now if there is none.
    Key,
    Token {
        token: String,
    },
}

/// `PUT /api/machines/{machine}/syncs/{file}`.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct SetSync {
    pub remote: String,
    pub branch: String,
    pub path: String,
    pub secret: Option<String>,
    pub schedule: SyncSchedule,
}

/// `POST /api/machines/{machine}/syncs`.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct AddSync {
    pub folder: String,
    #[serde(flatten)]
    pub sync: SetSync,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(tag = "what", rename_all = "camelCase")]
pub(crate) enum SyncSchedule {
    /// As it is.
    Keep,
    /// Only when someone asks for it.
    Never,
    /// In the form `OnCalendar=` takes.
    Calendar { at: String },
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct RemoveSync {
    /// Whether what is in the folder is stopped and goes too.
    pub containers: bool,
}

/// `POST /api/machines/{machine}/syncs/key`.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct SyncKey {
    /// The podman secret that has it.
    pub secret: String,
    /// Whether it's to be made.
    pub new: bool,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct PublicKey {
    pub key: String,
}

impl From<sync::Step> for SyncStep {
    fn from(step: sync::Step) -> Self {
        match step {
            sync::Step::Prepare => Self::Prepare,
            sync::Step::Fetch => Self::Fetch,
            sync::Step::Check => Self::Check,
            sync::Step::Pull => Self::Pull,
            sync::Step::Stop => Self::Stop,
            sync::Step::Update => Self::Update,
            sync::Step::Load => Self::Load,
            sync::Step::Start => Self::Start,
        }
    }
}

impl From<sync::Failure> for SyncFailure {
    fn from(failure: sync::Failure) -> Self {
        Self {
            again: !failure.is_final(),
            step: failure.step.into(),
            commit: failure.commit,
            reason: failure.reason,
            since: failure.since * 1000,
            edited: failure.edited,
        }
    }
}

impl From<sync::setup::Found> for GitSync {
    fn from(found: sync::setup::Found) -> Self {
        let sync::Record { commit, waiting } = found.record;
        let waiting = waiting.map(SyncFailure::from);
        let refused = commit.map(SyncFailure::from);
        let state = found.state;
        Self {
            file: found.file.to_string(),
            folder: found.folder.to_string(),
            remote: found.setup.remote,
            branch: found.setup.branch,
            path: found.setup.path,
            secret: found.setup.secret,
            timer: found.timer.map(Timer::from),
            commit: state.commit.map(|commit| GitCommit {
                id: commit.id,
                subject: commit.subject,
                time: commit.time * 1000,
                since: state.since * 1000,
            }),
            asked: (state.asked > 0).then_some(state.asked * 1000),
            failures: waiting.into_iter().chain(refused).collect(),
        }
    }
}

/// Whether a machine tells someone when a quadlet's service fails.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Alerts {
    pub state: AlertState,
    /// Null if nobody has said, or it can't be read.
    pub to: Option<AlertsTo>,
    /// Whether `curl` is there, which sends them.
    pub curl: bool,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub(crate) enum AlertState {
    Off,
    On,
    /// Something is missing, or from another version of sooth.
    Incomplete,
}

/// Where alerts go, without what can be a secret: whoever knows all of the address
/// can often send there or read along.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct AlertsTo {
    pub kind: AlertKind,
    pub host: String,
    /// Whether there is one.
    pub token: bool,
}

/// `PUT /api/machines/{machine}/alerts`.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct SetAlerts {
    /// Null to leave that as it is, and only write the rest anew.
    pub to: Option<AlertTarget>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct AlertTarget {
    pub kind: AlertKind,
    pub url: String,
    pub token: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub(crate) enum AlertKind {
    Ntfy,
    /// Any address that takes JSON.
    Webhook,
}

/// Without the address, which can be a secret.
impl std::fmt::Debug for AlertTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AlertTarget({:?})", self.kind)
    }
}

impl From<AlertKind> for TargetKind {
    fn from(kind: AlertKind) -> Self {
        match kind {
            AlertKind::Ntfy => Self::Ntfy,
            AlertKind::Webhook => Self::Webhook,
        }
    }
}

impl From<alerts::Alerts> for Alerts {
    fn from(alerts: alerts::Alerts) -> Self {
        Self {
            state: match alerts.state {
                alerts::AlertState::Off => AlertState::Off,
                alerts::AlertState::On => AlertState::On,
                alerts::AlertState::Incomplete => AlertState::Incomplete,
            },
            to: alerts.to.map(|to| AlertsTo {
                host: to.host().to_string(),
                kind: match to.kind {
                    TargetKind::Ntfy => AlertKind::Ntfy,
                    TargetKind::Webhook => AlertKind::Webhook,
                },
                token: to.token.is_some(),
            }),
            curl: alerts.curl,
        }
    }
}

/// The env files of a container.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct EnvFiles {
    pub files: Vec<EnvFile>,
    /// The hash of the quadlet, which names them.
    pub quadlet: String,
    /// Where a new one would be. Null if the quadlet can't get or lose a line
    /// before it's fixed.
    pub new: Option<String>,
    /// Whether there is a file at that place already.
    pub there: bool,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct EnvFile {
    /// What `EnvironmentFile=` says.
    pub written: String,
    /// Null if it's outside the quadlet folder, or only systemd knows.
    pub path: Option<String>,
    /// The full path on the machine, as far as that is known.
    pub place: String,
    /// Null if it's missing, outside, not text or not readable.
    pub file: Option<FileText>,
    pub missing: bool,
    /// Other containers that use it.
    #[serde(rename = "usedBy")]
    pub used_by: Vec<String>,
    /// Whether the quadlet itself names it, and not a drop-in.
    #[serde(rename = "inQuadlet")]
    pub in_quadlet: bool,
}

/// A first env file for a container.
#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct AddEnv {
    pub text: String,
    /// Of the quadlet, which gets a line for it.
    pub hash: String,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct RemoveEnv {
    /// What `EnvironmentFile=` says.
    pub written: String,
    /// Of the env file. Null if there is none to remove.
    pub hash: Option<String>,
    /// Of the quadlet, which loses the line for it.
    pub quadlet: String,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct FileText {
    /// The whole file.
    pub text: String,
    /// Which text it is. To be sent along when saving another.
    pub hash: String,
    pub problems: Vec<Problem>,
}

/// A line podman can't read. One of them makes podman ignore every quadlet in
/// the same folder.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Problem {
    /// Counted from 1.
    pub line: usize,
    pub message: String,
}

/// A text to try out: nothing is written.
#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct CheckRequest {
    pub text: String,
    pub place: Place,
}

/// Where a text to try out would be.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub(crate) enum Place {
    /// In place of the file.
    Here,
    /// The same, with the file in this folder.
    MovedTo(String),
    /// In a new file in this folder.
    NewIn(String),
}

/// What a text would do. Only what is new: what podman
/// already complains about now is left out.
#[derive(Debug, Default, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Check {
    /// If there are any, podman wasn't asked for the rest.
    pub problems: Vec<Problem>,
    /// Why podman wouldn't make a service of a file.
    pub errors: Vec<Complaint>,
    pub warnings: Vec<Complaint>,
    /// Services that would be gone.
    pub lost: Vec<String>,
    /// Services that would do something else than now.
    pub changed: Vec<String>,
}

/// Something podman says, in its own words.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Complaint {
    /// Counted from 1. Null if podman doesn't say which one it means.
    pub line: Option<usize>,
    pub message: String,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Save {
    pub text: String,
    /// The [`hash`](FileText::hash) of the text it's based on.
    pub hash: String,
    /// For a file that comes from git: then it's a commit, with this message.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub message: Option<String>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Create {
    /// With its ending.
    pub file: String,
    /// Empty for the quadlet folder itself. Made if there is none.
    pub folder: String,
    pub text: String,
    /// For a file that comes from git: then it's a commit, with this message.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub message: Option<String>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Move {
    /// Empty for the quadlet folder itself. Made if there is none.
    pub folder: String,
    pub hash: String,
    /// For a file that comes from git: then it's a commit, with this message.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub message: Option<String>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Remove {
    pub hash: String,
    /// Whether to remove what is only about it too: [`UnitDetails::own`].
    pub own: bool,
    /// For a file that comes from git: then it's a commit, with this message.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub message: Option<String>,
}

/// A drop-in or an env file to try out. Its path is inside the quadlet folder.
#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct CheckFile {
    pub path: String,
    pub text: String,
    /// Whether there should be none yet.
    pub new: bool,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct SaveFile {
    pub path: String,
    pub text: String,
    /// The [`hash`](FileText::hash) of the text it's based on, or null for a
    /// new file.
    pub hash: Option<String>,
    /// For a file that comes from git: then it's a commit, with this message.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub message: Option<String>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct RemoveFile {
    pub path: String,
    pub hash: String,
    /// For a file that comes from git: then it's a commit, with this message.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub message: Option<String>,
}

/// Another name or place for a folder, or for trying that out.
#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct RenameFolder {
    pub folder: String,
    pub to: String,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct RemoveFolder {
    pub folder: String,
}

/// A value for a secret or a variable.
#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct SetValue {
    pub name: String,
    pub value: String,
}

/// Which secret or variable.
#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Named {
    pub name: String,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct SecretValue {
    pub value: String,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct RegistryLogin {
    pub registry: String,
    pub user: String,
    pub password: String,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct LogOut {
    pub registry: String,
}

/// More about [`ErrorCode::Conflict`].
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct Conflict {
    /// Null if the file is gone.
    pub current: Option<FileText>,
}

/// One message of a unit's log. The first ones hold the end of what is there,
/// also after connecting again.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum LogEvent {
    Lines {
        lines: Vec<LogLine>,
    },
    /// Nothing follows.
    Failed {
        message: String,
    },
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(TS))]
pub(crate) struct LogLine {
    /// Milliseconds since 1970.
    pub time: u64,
    /// Which run of the service it is from. A new one begins at every start.
    pub run: Option<String>,
    /// The program that said it.
    pub program: String,
    pub message: String,
}

impl Machine {
    pub(crate) fn new(id: MachineId, ssh: Option<String>, snapshot: &Snapshot) -> Self {
        Self {
            id,
            ssh,
            rev: snapshot.rev,
            link: (&snapshot.link).into(),
            facts: snapshot.facts.as_deref().map(Facts::from),
            units: units(snapshot.units.values()),
            folder: snapshot.folder.as_ref().into(),
            supplies: snapshot.supplies.as_deref().map(Supplies::from),
        }
    }
}

impl Update {
    pub(crate) fn new(machine: MachineId, update: &model::Update) -> Self {
        Self {
            machine,
            since: update.since,
            rev: update.rev,
            link: update.link.as_ref().map(Link::from),
            facts: update.facts.as_deref().map(Facts::from),
            units: units(&update.units),
            removed: strings(&update.removed),
            folder: update.folder.as_deref().map(Folder::from),
            supplies: update.supplies.as_deref().map(Supplies::from),
        }
    }
}

fn units<'a>(all: impl IntoIterator<Item = &'a Arc<LiveUnit>>) -> Vec<Unit> {
    all.into_iter().map(|u| u.as_ref().into()).collect()
}

fn strings<'a, T: ToString + 'a>(all: impl IntoIterator<Item = &'a T>) -> Vec<String> {
    all.into_iter().map(T::to_string).collect()
}

impl From<&LinkState> for Link {
    fn from(link: &LinkState) -> Self {
        match link {
            LinkState::Connecting => Self::Connecting,
            LinkState::Online => Self::Online,
            LinkState::Offline { since, why } => Self::Offline {
                since: millis(*since),
                problem: why.as_ref().into(),
                message: why.to_string(),
            },
        }
    }
}

pub(crate) fn millis(time: SystemTime) -> u64 {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
}

impl From<&Error> for LinkProblem {
    fn from(error: &Error) -> Self {
        match error {
            Error::Ssh(SshProblem::UnknownKey(_)) => Self::UnknownKey,
            Error::Ssh(SshProblem::ChangedKey(_)) => Self::ChangedKey,
            Error::Ssh(SshProblem::Refused(_)) => Self::LoginRefused,
            Error::Ssh(SshProblem::Unreachable(_)) => Self::Unreachable,
            Error::Missing(_) => Self::MissingProgram,
            _ => Self::Other,
        }
    }
}

impl From<&host::facts::Facts> for Facts {
    fn from(facts: &host::facts::Facts) -> Self {
        Self {
            hostname: facts.hostname.clone(),
            user: facts.user.clone(),
            system: facts.system.clone(),
            podman: facts.podman.map(|v| v.to_string()),
            systemd: facts.systemd.map(|v| v.major.to_string()),
            generator: facts.generator,
            linger: facts.linger,
            selinux: facts.selinux,
        }
    }
}

impl From<&model::Folder> for Folder {
    fn from(folder: &model::Folder) -> Self {
        Self {
            folders: strings(&folder.folders),
            empty: strings(&folder.empty),
            drop_ins: strings(folder.drop_ins.keys()),
            not_text: strings(&folder.not_text),
            ignored: strings(&folder.ignored),
        }
    }
}

impl From<&host::supplies::Supplies> for Supplies {
    fn from(supplies: &host::supplies::Supplies) -> Self {
        let secrets = supplies.secrets.iter().map(|secret| Secret {
            name: secret.name.clone(),
            changed: secret.changed.clone(),
        });
        let volumes = supplies.volumes.iter().map(|volume| Volume {
            name: volume.name.clone(),
            driver: volume.driver.clone(),
        });
        let logins = supplies.logins.iter().map(|login| SavedLogin {
            registry: login.registry.clone(),
            user: login.user.clone(),
            session: login.session,
            saved: login.saved,
        });
        let variables = supplies.variables.iter().map(|variable| Variable {
            name: variable.name.clone(),
            value: variable.value.clone(),
            file: variable.file.clone(),
            ours: variable.is_ours(),
        });
        Self {
            secrets: secrets.collect(),
            volumes: volumes.collect(),
            problem: supplies.problem.clone(),
            logins: logins.collect(),
            variables: variables.collect(),
        }
    }
}

impl From<&LiveUnit> for Unit {
    fn from(live: &LiveUnit) -> Self {
        let unit = &live.whole;
        Self {
            file: unit.name.to_string(),
            folder: unit.folder.to_string(),
            kind: unit.kind().into(),
            service: live.service.to_string(),
            image: unit.get("Image").map(str::to_string),
            runs: live.image.as_ref().map(|image| image.name.clone()),
            image_from: live
                .image
                .as_ref()
                .and_then(|image| Some(image.from.as_ref()?.to_string())),
            auto_update: (unit.kind() == UnitKind::Container)
                .then(|| unit.file.auto_update())
                .flatten()
                .map(Into::into),
            pod: unit
                .get("Pod")
                .filter(|pod| unit.kind() == UnitKind::Container && pod.ends_with(".pod"))
                .map(str::to_string),
            ports: live.ports.iter().map(Port::from).collect(),
            on_host_network: live.on_host_network,
            drop_ins: strings(&live.drop_ins),
            secrets: strings(&refs::secrets(unit)),
            variables: strings(&refs::variables(unit)),
            needed_variables: strings(&refs::needed_variables(unit)),
            volumes: live.volumes.clone(),
            syncs: folder_of(unit).map(|folder| folder.to_string()),
            state: live.state.as_ref().map(|state| UnitState {
                loaded: state.loaded,
                active: state.active.into(),
                sub: state.sub.clone(),
            }),
        }
    }
}

impl From<&UnitPort> for Port {
    fn from(port: &UnitPort) -> Self {
        let mapping = &port.mapping;
        let answering = port.answering.iter().map(|(file, why)| Answering {
            file: file.to_string(),
            declared: *why == Why::Declared,
        });
        Self {
            address: mapping.address.clone(),
            by: mapping.unit.to_string(),
            host_network: mapping.source == Source::HostNetwork,
            answering: answering.collect(),
            clashes: strings(&port.clashes),
            host: mapping.host.map(|range| range.to_string()),
            container: mapping.container.range.to_string(),
            protocol: mapping.container.protocol.as_str().to_string(),
        }
    }
}

impl UnitUsage {
    pub(crate) fn new(file: &FileName, usage: &systemd::Usage) -> Self {
        let micros = |time: Duration| u64::try_from(time.as_micros()).unwrap_or(u64::MAX);
        Self {
            file: file.to_string(),
            cpu: usage.cpu.map(micros),
            memory: usage.memory,
            since: usage.since.map(|time| time / 1000),
        }
    }
}

impl From<&QuadletFile> for FileText {
    fn from(file: &QuadletFile) -> Self {
        let text = file.to_string();
        Self {
            hash: Revision::of(&text).as_str().to_string(),
            text,
            problems: problems(file),
        }
    }
}

impl FileText {
    /// Of an env file, which has other rules.
    pub(crate) fn env(text: String) -> Self {
        Self {
            hash: Revision::of(&text).as_str().to_string(),
            problems: said(env::problems(&text)),
            text,
        }
    }
}

pub(crate) fn problems(file: &QuadletFile) -> Vec<Problem> {
    said(file.problems())
}

pub(crate) fn said(problems: Vec<quadlet::Problem>) -> Vec<Problem> {
    let problems = problems.into_iter().map(|p| Problem {
        line: p.line,
        message: p.kind.to_string(),
    });
    problems.collect()
}

impl Check {
    pub(crate) fn new(file: &QuadletFile, check: host::check::Check) -> Self {
        let complaints = |all: Vec<String>| all.into_iter().map(|m| Complaint::new(file, m));
        Self {
            problems: Vec::new(),
            errors: complaints(check.errors).collect(),
            warnings: complaints(check.warnings).collect(),
            lost: strings(&check.lost),
            changed: strings(&check.changed),
        }
    }
}

impl Complaint {
    /// Podman only names the key, as in `unsupported key 'Imge' in group
    /// 'Container' in web.container`.
    fn new(file: &QuadletFile, message: String) -> Self {
        let quoted = |after: &str| {
            let (_, rest) = message.split_once(after)?;
            Some(rest.split_once('\'')?.0)
        };
        let line = quoted("unsupported key '")
            .zip(quoted("' in group '"))
            .and_then(|(key, section)| {
                let mut entries = file.entries();
                entries.find(|e| e.key == key && e.section == section)
            })
            .map(|entry| entry.line);
        Self { line, message }
    }
}

impl LogEvent {
    pub(crate) fn failed(why: &Error) -> Self {
        Self::Failed {
            message: why.to_string(),
        }
    }
}

impl From<journal::LogLine> for LogLine {
    fn from(line: journal::LogLine) -> Self {
        Self {
            time: line.time / 1000,
            run: line.run,
            program: line.program,
            message: line.message,
        }
    }
}

impl From<Action> for systemd::Action {
    fn from(action: Action) -> Self {
        match action {
            Action::Start => Self::Start,
            Action::Stop => Self::Stop,
            Action::Restart => Self::Restart,
        }
    }
}

impl From<UnitKind> for Kind {
    fn from(kind: UnitKind) -> Self {
        match kind {
            UnitKind::Container => Self::Container,
            UnitKind::Volume => Self::Volume,
            UnitKind::Network => Self::Network,
            UnitKind::Pod => Self::Pod,
            UnitKind::Kube => Self::Kube,
            UnitKind::Build => Self::Build,
            UnitKind::Image => Self::Image,
        }
    }
}

impl From<Active> for ActiveState {
    fn from(active: Active) -> Self {
        match active {
            Active::Active => Self::Active,
            Active::Reloading => Self::Reloading,
            Active::Inactive => Self::Inactive,
            Active::Failed => Self::Failed,
            Active::Activating => Self::Activating,
            Active::Deactivating => Self::Deactivating,
            Active::Other => Self::Other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complaints_find_their_line() {
        let file =
            QuadletFile::parse("[Unit]\nImge=x\n[Container]\nImage=a \\\n  b\n# Imge\nImge=x\n");
        let line = |message: &str| Complaint::new(&file, message.to_string()).line;
        let said = "converting \"a.container\": unsupported key 'Imge' in group 'Container' in a.container";
        assert_eq!(line(said), Some(7));
        // In a drop-in, say.
        let elsewhere = "unsupported key 'Other' in group 'Container' in a.container.d/x.conf";
        assert_eq!(line(elsewhere), None);
        assert_eq!(line("invalid published port '1:2:3:4:5'"), None);
    }

    #[test]
    fn typescript_is_up_to_date() {
        let config = ts_rs::Config::new().with_large_int("number");
        let mut text =
            "// Generated from crates/server/src/types.rs by `just types`.\n".to_string();
        let mut add = |docs: Option<String>, declaration: String| {
            text += &format!("\n{}export {declaration}\n", docs.unwrap_or_default());
        };
        macro_rules! declare {
            ($($t:ty),*) => { $(add(<$t>::docs(), <$t>::decl(&config));)* };
        }
        declare!(
            ErrorCode,
            ErrorBody,
            Login,
            ActionRequest,
            Action,
            ActionsRequest,
            UnitName,
            ActionResult,
            Usage,
            UnitUsage,
            SshAddress,
            Tested,
            HostKey,
            TrustKey,
            AddMachine,
            Event,
            Machine,
            Update,
            Link,
            LinkProblem,
            Facts,
            Folder,
            Supplies,
            Secret,
            SavedLogin,
            Volume,
            Variable,
            Unit,
            Port,
            Answering,
            Answers,
            Suggestion,
            Kind,
            UnitState,
            ActiveState,
            UnitDetails,
            DropIn,
            MachineDefault,
            Timer,
            TimerRun,
            TimerWhen,
            TimerSince,
            Brought,
            Committed,
            GitTarget,
            EditSeen,
            GitAccess,
            GitChange,
            GitSync,
            InGit,
            LocalEdit,
            LocalEdits,
            LookInGit,
            SetGitAccess,
            SettleEdits,
            GitCommit,
            SyncFailure,
            SyncStep,
            SetSync,
            AddSync,
            SyncSchedule,
            RemoveSync,
            SyncKey,
            PublicKey,
            Alerts,
            AlertState,
            AlertsTo,
            SetAlerts,
            AlertTarget,
            AlertKind,
            EnvFiles,
            EnvFile,
            AddEnv,
            RemoveEnv,
            FileText,
            Problem,
            CheckRequest,
            Place,
            Check,
            Complaint,
            Save,
            Create,
            Move,
            Remove,
            CheckFile,
            SaveFile,
            RemoveFile,
            RenameFolder,
            RemoveFolder,
            SetValue,
            Named,
            SecretValue,
            RegistryLogin,
            LogOut,
            Conflict,
            LogEvent,
            LogLine,
            AutoUpdate,
            ImageUpdates,
            UpdateRun,
            ImageUpdate,
            UpdateDone,
            ContainerTag,
            Series,
            Upgrade,
            ContainerImage,
            ImagePage,
            HealthCheck,
            Backups,
            Backup,
            BackUp,
            Restore,
            BackupFile,
            BackupFolder,
            VolumeSize,
            BackupEvent,
            BackupStep,
            AfterProblem,
            SwitchRequest,
            Switch,
            SwitchEvent,
            SwitchStep,
            SeriesCheck,
            SetUpdateTimer,
            WantedUpdates,
            UpdateSuggestion,
            UnitLook,
            AtBoot,
            SetAtBoot,
            Generated,
            Happened,
            Happening,
            RenewRequest,
            RenewEvent,
            RenewStep,
            FromV1,
            OldPort,
            OldSync,
            Settings,
            Author,
            SetAuthor,
            SetChecks,
            SetPassword
        );
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../web/src/api/types.ts");
        if std::env::var_os("UPDATE_TYPES").is_some() {
            std::fs::write(path, &text).unwrap();
        }
        let there = std::fs::read_to_string(path).unwrap_or_default();
        assert!(
            there == text,
            "web/src/api/types.ts is out of date: run `just types`"
        );
    }
}
