// Generated from crates/server/src/types.rs by `just types`.

export type ErrorCode = "notLoggedIn" | "wrongPassword" | "tooManyAttempts" | "badRequest" | "noCsrfHeader" | "notFound" | "offline" | "machine" | "unitFailed" | "conflict" | "git" | "unreadable" | "notReloaded" | "exists" | "inUse" | "internal";

/**
 * The body of every answer that isn't a success.
 */
export type ApiError = { code: ErrorCode, 
/**
 * For people.
 */
message: string, 
/**
 * What it holds depends on the code.
 */
details: unknown, };

export type Login = { password: string, };

export type ActionRequest = { action: Action, };

export type Action = "start" | "stop" | "restart";

export type ActionsRequest = { action: Action, units: Array<UnitName>, };

/**
 * Which unit.
 */
export type UnitName = { machine: string, file: string, };

/**
 * One message of `POST /api/actions`: how it went for one of the units.
 */
export type ActionResult = { unit: UnitName, 
/**
 * Null if it worked.
 */
problem: ApiError | null, };

/**
 * What the units that were asked about take up now. Those that aren't up are
 * left out.
 */
export type Usage = { 
/**
 * When it was read, in milliseconds. Only good for comparing with another.
 */
at: number, units: Array<UnitUsage>, };

/**
 * Null is what systemd doesn't count.
 */
export type UnitUsage = { file: string, 
/**
 * Processor time since it started, in microseconds.
 */
cpu: number | null, 
/**
 * In bytes.
 */
memory: number | null, 
/**
 * Up since when, in milliseconds since 1970.
 */
since: number | null, };

/**
 * Where to connect, in the form `ssh` takes.
 */
export type SshAddress = { ssh: string, };

/**
 * What came of trying to connect to a machine.
 */
export type Tested = { "result": "works", facts: Facts, 
/**
 * How many are there already.
 */
quadlets: number, } | { "result": "failed", problem: LinkProblem, message: string, };

/**
 * The key a machine shows. For people to compare with the one it has.
 */
export type HostKey = { 
/**
 * Such as `ED25519`.
 */
kind: string, 
/**
 * `SHA256:…`.
 */
fingerprint: string, };

/**
 * The one that was compared. Another one is refused.
 */
export type TrustKey = { ssh: string, fingerprint: string, };

/**
 * A machine to look after from now on.
 */
export type AddMachine = { name: string, ssh: string, };

/**
 * One message of `GET /api/events`. The first is a snapshot. So is the first
 * after a machine was added or removed, and after connecting again.
 */
export type Event = { "type": "snapshot", machines: Array<Machine>, } | { "type": "update" } & Update;

/**
 * All that is known about a machine.
 */
export type Machine = { id: string, 
/**
 * What to give `ssh` to get there. Null for the one sooth runs on.
 */
ssh: string | null, 
/**
 * Goes up with each change.
 */
rev: number, link: Link, 
/**
 * Null until the machine was reached once.
 */
facts: Facts | null, units: Array<Unit>, folder: Folder, 
/**
 * Null until podman has said what there is.
 */
supplies: Supplies | null, };

/**
 * What has changed on a machine. What is missing is as it was.
 */
export type Update = { machine: string, 
/**
 * The `rev` this has to be added to.
 */
since: number, rev: number, link?: Link, facts?: Facts, 
/**
 * New ones and changed ones, each complete.
 */
units: Array<Unit>, 
/**
 * The files of those that are gone.
 */
removed: Array<string>, folder?: Folder, supplies?: Supplies, };

export type Link = { "state": "connecting" } | { "state": "online" } | { "state": "offline", 
/**
 * Milliseconds since 1970.
 */
since: number, problem: LinkProblem, message: string, };

/**
 * Why a machine is offline, where that decides what the user can do.
 */
export type LinkProblem = "unknownKey" | "changedKey" | "loginRefused" | "unreachable" | "missingProgram" | "other";

export type Facts = { hostname: string, user: string, system: string, 
/**
 * Null if it isn't installed. The same for systemd.
 */
podman: string | null, systemd: string | null, 
/**
 * Whether podman's part that reads quadlets is there.
 */
generator: boolean, 
/**
 * Whether services run while nobody is logged in.
 */
linger: boolean, selinux: boolean, };

/**
 * What the quadlet folder has besides quadlets.
 */
export type Folder = { folders: Array<string>, 
/**
 * Those with nothing in them at all.
 */
empty: Array<string>, dropIns: Array<string>, 
/**
 * Files that aren't text, so nobody can read them.
 */
notText: Array<string>, 
/**
 * Quadlets podman ignores: another folder has one of that name.
 */
ignored: Array<string>, };

/**
 * What quadlets get from the machine besides their files.
 */
export type Supplies = { secrets: Array<Secret>, 
/**
 * Those with a name. Podman makes others for one container only, and removes them
 * with it.
 */
volumes: Array<Volume>, 
/**
 * Why nobody knows which of these there are, or only which there were.
 */
problem: string | null, 
/**
 * The registries podman can log in to.
 */
logins: Array<SavedLogin>, 
/**
 * Those someone has set for this user, and others that quadlets use.
 */
variables: Array<Variable>, };

/**
 * A podman secret. Its value is only sent when asked for.
 */
export type Secret = { name: string, 
/**
 * When it got its value, in the form of RFC 3339.
 */
changed: string, };

export type SavedLogin = { registry: string, 
/**
 * Null if podman can't say.
 */
user: string | null, 
/**
 * Whether the login podman uses is gone after a restart.
 */
session: boolean, 
/**
 * Whether there is one that isn't. With `session` too, it's another one.
 */
saved: boolean, };

export type Volume = { name: string, driver: string, };

/**
 * Something quadlets can use as `${NAME}`.
 */
export type Variable = { name: string, 
/**
 * What services get. Null if systemd hasn't read the file yet.
 */
value: string | null, 
/**
 * The file in `environment.d` that sets it. Null if it comes from
 * somewhere else.
 */
file: string | null, 
/**
 * Whether that is the one sooth writes. It changes no others.
 */
ours: boolean, };

/**
 * A quadlet. Its text isn't part of it: that can hold passwords, and is only
 * sent when asked for.
 */
export type Unit = { 
/**
 * Unique on its machine.
 */
file: string, 
/**
 * Empty for the quadlet folder itself.
 */
folder: string, kind: Kind, service: string, 
/**
 * What `Image=` says, which can be another quadlet's file.
 */
image: string | null, 
/**
 * The image a container runs, as podman knows it.
 */
runs: string | null, 
/**
 * The file with the line that says so: its own, or that of its `.image`. Null if
 * there is none, as for an image that is built on the machine.
 */
imageFrom: string | null, 
/**
 * Which new images podman may put in its place by itself.
 */
autoUpdate: AutoUpdate | null, 
/**
 * The file of the pod it's in. It may not exist.
 */
pod: string | null, 
/**
 * Where it can be reached.
 */
ports: Array<Port>, 
/**
 * Whether it shares the machine's network. Then only `ExposeHostPort=` says
 * which ports it has.
 */
onHostNetwork: boolean, 
/**
 * The drop-ins that apply to it, in the order podman adds them.
 */
dropIns: Array<string>, 
/**
 * The podman secrets it gets.
 */
secrets: Array<string>, 
/**
 * The variables of the machine it uses.
 */
variables: Array<string>, 
/**
 * Those of them that are empty if the machine doesn't have them.
 */
neededVariables: Array<string>, 
/**
 * The volumes it uses, as podman calls them. For a `.volume` the one it makes.
 */
volumes: Array<string>, 
/**
 * The folder it brings up to date from git, if that is what it's for.
 */
syncs: string | null, 
/**
 * Null if systemd can't say, as for a template.
 */
state: UnitState | null, };

export type Port = { 
/**
 * On the machine: a number or a range. Null if podman picks one.
 */
host: string | null, 
/**
 * The only address of the machine it's open on. Null for all.
 */
address: string | null, 
/**
 * Inside the container.
 */
container: string, protocol: string, 
/**
 * The quadlet that opens it: the unit itself or its pod.
 */
by: string, 
/**
 * Whether that is because it shares the machine's network.
 */
hostNetwork: boolean, 
/**
 * The containers in the pod that answer. Empty if nobody knows, and
 * without a pod.
 */
answering: Array<Answering>, 
/**
 * Other quadlets that want the same port.
 */
clashes: Array<string>, };

export type Answering = { file: string, 
/**
 * Whether its quadlet says so. Otherwise it's its image.
 */
declared: boolean, };

/**
 * `80`, `53/udp` or `5000-5010/tcp`, and whether this container answers on it.
 */
export type Answers = { port: string, answers: boolean, };

/**
 * A quadlet and what it could be. Nothing is written.
 */
export type Suggestion = { text: string, hash: string, suggested: string, };

export type Kind = "container" | "volume" | "network" | "pod" | "kube" | "build" | "image";

export type UnitState = { 
/**
 * False if systemd has no such service: podman rejects the file, or
 * systemd hasn't been told about it yet.
 */
loaded: boolean, active: ActiveState, 
/**
 * systemd's finer state, such as `running`.
 */
sub: string, };

export type ActiveState = "active" | "reloading" | "inactive" | "failed" | "activating" | "deactivating" | "other";

/**
 * More about a quadlet, for whoever is looking at it.
 */
export type UnitDetails = { 
/**
 * Files of the quadlets it refers to, as far as they exist.
 */
uses: Array<string>, 
/**
 * Files of the quadlets that refer to it.
 */
usedBy: Array<string>, 
/**
 * Those that apply to it, in the order podman adds them.
 */
dropIns: Array<DropIn>, 
/**
 * Files beside it that are only about it: its own drop-ins, and env files
 * nothing else uses. They move with it.
 */
own: Array<string>, 
/**
 * The whole file.
 */
text: string, 
/**
 * Which text it is. To be sent along when saving another.
 */
hash: string, problems: Array<Problem>, };

export type DropIn = { path: string, 
/**
 * Whether it's in a folder that is also about other quadlets.
 */
shared: boolean, 
/**
 * The whole file.
 */
text: string, 
/**
 * Which text it is. To be sent along when saving another.
 */
hash: string, problems: Array<Problem>, };

/**
 * A drop-in for many quadlets of a machine.
 */
export type MachineDefault = { path: string, kind: Kind, 
/**
 * It's for those whose names begin with this. Empty if it's for all.
 */
beginning: string, 
/**
 * The whole file.
 */
text: string, 
/**
 * Which text it is. To be sent along when saving another.
 */
hash: string, problems: Array<Problem>, };

/**
 * Something systemd starts by the clock.
 */
export type Timer = { 
/**
 * With `.timer`.
 */
name: string, description: string, 
/**
 * Any of them starts it.
 */
waitsFor: Array<TimerWhen>, 
/**
 * The unit it starts, mostly a service.
 */
starts: string, 
/**
 * The timer's own state. If it isn't active it starts nothing.
 */
active: ActiveState, 
/**
 * Whether it's active again after the machine has restarted.
 */
startsAtBoot: boolean, 
/**
 * In milliseconds since 1970, as is `last`. Null if nothing is planned, for
 * example while what it starts still runs.
 */
next: number | null, last: number | null, 
/**
 * Null if it doesn't start a service.
 */
run: TimerRun | null, };

/**
 * The last run of what a timer starts, whoever has started it.
 */
export type TimerRun = { active: ActiveState, 
/**
 * `success`, also if it hasn't run since the machine was started. Otherwise
 * what went wrong, such as `exit-code`.
 */
result: string, };

export type TimerWhen = { "what": "calendar", at: string, } | { "what": "after", seconds: number, since: TimerSince, };

export type TimerSince = "timerStarted" | "boot" | "login" | "began" | "ended";

export type Brought = { 
/**
 * Null if the machine has the commit, and all is well.
 */
failure: SyncFailure | null, 
/**
 * Whether it doesn't have it yet, because its folder is synced only if someone asks.
 */
waits: boolean, };

/**
 * The answer to a change that was committed and pushed. Whether the machine has it is
 * asked with `GET /api/machines/{machine}/syncs/{file}/commits/{commit}`.
 */
export type Committed = { commit: string, 
/**
 * Where it goes now. The first one is where it was made.
 */
targets: Array<GitTarget>, };

/**
 * A folder that comes from git, on one of the machines.
 */
export type GitTarget = { machine: string, 
/**
 * The quadlet of its sync.
 */
sync: string, folder: string, };

export type EditSeen = { path: string, hash: string | null, };

/**
 * How sooth gets to a repository.
 */
export type GitAccess = { remote: string, bySsh: boolean, 
/**
 * Of the key that sooth has just for this one. Without a key and a token it goes by
 * what git does for the user that sooth runs as.
 */
publicKey: string | null, token: boolean, 
/**
 * Why it can't push there, if it can't.
 */
problem: string | null, };

/**
 * A commit that changed a file.
 */
export type GitChange = { id: string, 
/**
 * In milliseconds since 1970.
 */
time: number, author: string, subject: string, 
/**
 * The file before and after. Null if there was none.
 */
before: string | null, after: string | null, 
/**
 * Whether the machine has it. Null if nobody knows.
 */
there: boolean | null, };

/**
 * A folder that a machine brings up to date from git.
 */
export type GitSync = { 
/**
 * The quadlet that does it.
 */
file: string, 
/**
 * The folder in the quadlet folder.
 */
folder: string, remote: string, branch: string, 
/**
 * The folder in the repository. Empty for all of it.
 */
path: string, 
/**
 * The podman secret with the key or the token.
 */
secret: string | null, 
/**
 * Null if nothing starts it by the clock.
 */
timer: Timer | null, 
/**
 * The one whose files are in place. Null before the first time.
 */
commit: GitCommit | null, 
/**
 * When the server has last said what it has, in milliseconds since 1970.
 */
asked: number | null, 
/**
 * What nothing has solved so far, the latest first. There can be two, because
 * the server can be away while a commit is known to be bad.
 */
failures: Array<SyncFailure>, };

export type InGit = { 
/**
 * Whether the repository could be read. If not, nothing is known of the file.
 */
reached: boolean, 
/**
 * Null if it isn't in the repository.
 */
file: FileText | null, 
/**
 * Why sooth can't push, or can't even read.
 */
problem: string | null, 
/**
 * Where else a change of this file goes, as far as sooth has seen the machines.
 */
shared: Array<GitTarget>, };

/**
 * A file of the repository that was changed on the machine.
 */
export type LocalEdit = { 
/**
 * In the repository.
 */
path: string, 
/**
 * Of what is on the machine. Null if there is nothing any more, or no text.
 */
hash: string | null, 
/**
 * If it isn't, sooth can neither show nor commit it.
 */
isText: boolean, 
/**
 * As it was committed, and as it is on the machine. Null if there is no file.
 */
before: string | null, after: string | null, 
/**
 * Whether the repository has another version by now.
 */
newer: boolean, };

export type LocalEdits = { files: Array<LocalEdit>, 
/**
 * Where else they go if they are committed.
 */
shared: Array<GitTarget>, };

export type LookInGit = { 
/**
 * In the quadlet folder.
 */
path: string, 
/**
 * It's to be deleted or moved. If it's a link that's only about the link, so who
 * else has what it leads to doesn't matter.
 */
removing?: boolean, };

export type SetGitAccess = { "login": "users" } | { "login": "key" } | { "login": "token", token: string, };

export type SettleEdits = { 
/**
 * All of them, as they were looked at.
 */
files: Array<EditSeen>, 
/**
 * Commits them. Without one they are discarded.
 */
message?: string, };

export type GitCommit = { id: string, 
/**
 * The first line of its message.
 */
subject: string, 
/**
 * In milliseconds since 1970: when it was made, and since when it's in place.
 */
time: number, since: number, };

export type SyncFailure = { step: SyncStep, 
/**
 * Null if it's about none in particular.
 */
commit: string | null, 
/**
 * In the words of whoever refused.
 */
reason: string, since: number, 
/**
 * Whether the next run tries again. Otherwise only another commit helps, or
 * someone who asks for it.
 */
again: boolean, 
/**
 * The files that were changed on the machine, if that is why.
 */
edited: Array<string>, };

export type SyncStep = "prepare" | "fetch" | "check" | "pull" | "stop" | "update" | "load" | "start";

/**
 * `PUT /api/machines/{machine}/syncs/{file}`.
 */
export type SetSync = { remote: string, branch: string, path: string, secret: string | null, schedule: SyncSchedule, };

/**
 * `POST /api/machines/{machine}/syncs`.
 */
export type AddSync = { folder: string, remote: string, branch: string, path: string, secret: string | null, schedule: SyncSchedule, };

export type SyncSchedule = { "what": "keep" } | { "what": "never" } | { "what": "calendar", at: string, };

export type RemoveSync = { 
/**
 * Whether what is in the folder is stopped and goes too.
 */
containers: boolean, };

/**
 * `POST /api/machines/{machine}/syncs/key`.
 */
export type SyncKey = { 
/**
 * The podman secret that has it.
 */
secret: string, 
/**
 * Whether it's to be made.
 */
new: boolean, };

export type PublicKey = { key: string, };

/**
 * Whether a machine tells someone when a quadlet's service fails.
 */
export type Alerts = { state: AlertState, 
/**
 * Null if nobody has said, or it can't be read.
 */
to: AlertsTo | null, 
/**
 * Whether `curl` is there, which sends them.
 */
curl: boolean, };

export type AlertState = "off" | "on" | "incomplete";

/**
 * Where alerts go, without what can be a secret: whoever knows all of the address
 * can often send there or read along.
 */
export type AlertsTo = { kind: AlertKind, host: string, 
/**
 * Whether there is one.
 */
token: boolean, };

/**
 * `PUT /api/machines/{machine}/alerts`.
 */
export type SetAlerts = { 
/**
 * Null to leave that as it is, and only write the rest anew.
 */
to: AlertTarget | null, };

export type AlertTarget = { kind: AlertKind, url: string, token: string | null, };

export type AlertKind = "ntfy" | "webhook";

/**
 * The env files of a container.
 */
export type EnvFiles = { files: Array<EnvFile>, 
/**
 * The hash of the quadlet, which names them.
 */
quadlet: string, 
/**
 * Where a new one would be. Null if the quadlet can't get or lose a line
 * before it's fixed.
 */
new: string | null, 
/**
 * Whether there is a file at that place already.
 */
there: boolean, };

export type EnvFile = { 
/**
 * What `EnvironmentFile=` says.
 */
written: string, 
/**
 * Null if it's outside the quadlet folder, or only systemd knows.
 */
path: string | null, 
/**
 * The full path on the machine, as far as that is known.
 */
place: string, 
/**
 * Null if it's missing, outside, not text or not readable.
 */
file: FileText | null, missing: boolean, 
/**
 * Other containers that use it.
 */
usedBy: Array<string>, 
/**
 * Whether the quadlet itself names it, and not a drop-in.
 */
inQuadlet: boolean, };

/**
 * A first env file for a container.
 */
export type AddEnv = { text: string, 
/**
 * Of the quadlet, which gets a line for it.
 */
hash: string, };

export type RemoveEnv = { 
/**
 * What `EnvironmentFile=` says.
 */
written: string, 
/**
 * Of the env file. Null if there is none to remove.
 */
hash: string | null, 
/**
 * Of the quadlet, which loses the line for it.
 */
quadlet: string, };

export type FileText = { 
/**
 * The whole file.
 */
text: string, 
/**
 * Which text it is. To be sent along when saving another.
 */
hash: string, problems: Array<Problem>, };

/**
 * A line podman can't read. One of them makes podman ignore every quadlet in
 * the same folder.
 */
export type Problem = { 
/**
 * Counted from 1.
 */
line: number, message: string, };

/**
 * A text to try out: nothing is written.
 */
export type CheckRequest = { text: string, place: Place, };

/**
 * Where a text to try out would be.
 */
export type Place = "here" | { "movedTo": string } | { "newIn": string };

/**
 * What a text would do. Only what is new: what podman
 * already complains about now is left out.
 */
export type Check = { 
/**
 * If there are any, podman wasn't asked for the rest.
 */
problems: Array<Problem>, 
/**
 * Why podman wouldn't make a service of a file.
 */
errors: Array<Complaint>, warnings: Array<Complaint>, 
/**
 * Services that would be gone.
 */
lost: Array<string>, 
/**
 * Services that would do something else than now.
 */
changed: Array<string>, };

/**
 * Something podman says, in its own words.
 */
export type Complaint = { 
/**
 * Counted from 1. Null if podman doesn't say which one it means.
 */
line: number | null, message: string, };

export type Save = { text: string, 
/**
 * The [`hash`](FileText::hash) of the text it's based on.
 */
hash: string, 
/**
 * For a file that comes from git: then it's a commit, with this message.
 */
message?: string, };

export type Create = { 
/**
 * With its ending.
 */
file: string, 
/**
 * Empty for the quadlet folder itself. Made if there is none.
 */
folder: string, text: string, 
/**
 * For a file that comes from git: then it's a commit, with this message.
 */
message?: string, };

export type Move = { 
/**
 * Empty for the quadlet folder itself. Made if there is none.
 */
folder: string, hash: string, 
/**
 * For a file that comes from git: then it's a commit, with this message.
 */
message?: string, };

export type Remove = { hash: string, 
/**
 * Whether to remove what is only about it too: [`UnitDetails::own`].
 */
own: boolean, 
/**
 * For a file that comes from git: then it's a commit, with this message.
 */
message?: string, };

/**
 * A drop-in or an env file to try out. Its path is inside the quadlet folder.
 */
export type CheckFile = { path: string, text: string, 
/**
 * Whether there should be none yet.
 */
new: boolean, };

export type SaveFile = { path: string, text: string, 
/**
 * The [`hash`](FileText::hash) of the text it's based on, or null for a
 * new file.
 */
hash: string | null, 
/**
 * For a file that comes from git: then it's a commit, with this message.
 */
message?: string, };

export type RemoveFile = { path: string, hash: string, 
/**
 * For a file that comes from git: then it's a commit, with this message.
 */
message?: string, };

/**
 * Another name or place for a folder, or for trying that out.
 */
export type RenameFolder = { folder: string, to: string, };

export type RemoveFolder = { folder: string, };

/**
 * A value for a secret or a variable.
 */
export type SetValue = { name: string, value: string, };

/**
 * Which secret or variable.
 */
export type Named = { name: string, };

export type SecretValue = { value: string, };

export type RegistryLogin = { registry: string, user: string, password: string, };

export type LogOut = { registry: string, };

/**
 * More about [`ErrorCode::Conflict`].
 */
export type Conflict = { 
/**
 * Null if the file is gone.
 */
current: FileText | null, };

/**
 * One message of a unit's log. The first ones hold the end of what is there,
 * also after connecting again.
 */
export type LogEvent = { "type": "lines", lines: Array<LogLine>, } | { "type": "failed", message: string, };

export type LogLine = { 
/**
 * Milliseconds since 1970.
 */
time: number, 
/**
 * Which run of the service it is from. A new one begins at every start.
 */
run: string | null, 
/**
 * The program that said it.
 */
program: string, message: string, };

export type AutoUpdate = "registry" | "local";

/**
 * What is known about new images on a machine. All times are in milliseconds since
 * 1970.
 */
export type ImageUpdates = { 
/**
 * Podman's own timer. Null if podman came without it.
 */
timer: Timer | null, 
/**
 * Whether podman is at it now.
 */
running: boolean, 
/**
 * Null if there is nothing about it in the log.
 */
last: UpdateRun | null, 
/**
 * Why the log can't be read.
 */
logProblem: string | null, 
/**
 * Whether the registries are being asked. Then the rest is what is known so far.
 */
checking: boolean, 
/**
 * When podman was last asked what is waiting.
 */
checked: number | null, 
/**
 * What the next run would do.
 */
waiting: Array<ImageUpdate>, 
/**
 * What podman said about it, if some of it didn't work.
 */
problem: string | null, 
/**
 * Those of the containers with a version in their tag, as far as they are known.
 */
tags: Array<ContainerTag>, 
/**
 * All containers.
 */
images: Array<ContainerImage>, };

export type UpdateRun = { at: number, updates: Array<ImageUpdate>, problem: string | null, };

export type ImageUpdate = { service: string, 
/**
 * Null if it isn't one of the quadlets.
 */
file: string | null, image: string, done: UpdateDone, };

export type UpdateDone = "nothing" | "waiting" | "updated" | "rolledBack" | "failed";

export type ContainerTag = { file: string, 
/**
 * The image without its tag: `docker.io/library/postgres`.
 */
image: string, 
/**
 * Whether the tag moves on to new versions, as `16` does to each 16.x.
 */
moves: boolean, 
/**
 * Tags that do, which it could have instead. The narrowest comes first.
 */
follow: Array<Series>, 
/**
 * Later versions, which it only gets if someone changes the tag. The latest comes
 * first, with the best tag for it before others.
 */
upgrades: Array<Upgrade>, 
/**
 * Why the registry's tags aren't known.
 */
problem: string | null, };

export type Series = { tag: string, 
/**
 * The newest version it covers.
 */
newest: string, };

export type Upgrade = { tag: string, 
/**
 * The version that is now: the tag itself, unless it moves on.
 */
newest: string, moves: boolean, };

/**
 * What a container has now, which can be older than its tag.
 */
export type ContainerImage = { file: string, 
/**
 * Null if it isn't running, or if that can't be told for sure.
 */
version: string | null, page: ImagePage | null, 
/**
 * Null if it isn't running, and the quadlet has no check.
 */
health: HealthCheck | null, };

/**
 * Where to read about an image.
 */
export type ImagePage = { url: string, 
/**
 * Whether it lists what is new in each version.
 */
releases: boolean, };

/**
 * Whether podman notices that an app starts but doesn't work.
 */
export type HealthCheck = "none" | "ignored" | "waits";

/**
 * A machine's backups of volumes.
 */
export type Backups = { 
/**
 * Its full path.
 */
folder: string, 
/**
 * Whether someone has chosen it.
 */
chosen: boolean, 
/**
 * Why nobody knows which there are.
 */
problem: string | null, 
/**
 * In bytes, on the disk that has the folder.
 */
free: number | null, 
/**
 * Whether one is being made or restored right now.
 */
running: boolean, 
/**
 * The newest first.
 */
files: Array<Backup>, };

export type Backup = { file: string, volume: string, 
/**
 * In milliseconds since 1970.
 */
at: number, 
/**
 * In bytes.
 */
size: number, };

export type BackUp = { volumes: Array<string>, };

export type Restore = { 
/**
 * Its name says which volume it's for.
 */
file: string, 
/**
 * Whether to back up what is in the volume now.
 */
first: boolean, };

export type BackupFile = { file: string, };

export type BackupFolder = { 
/**
 * Null for the usual one.
 */
folder: string | null, };

export type VolumeSize = { 
/**
 * In bytes. Null for one that is only there while something uses it, such as a
 * network drive.
 */
size: number | null, };

/**
 * How far it is. The last one is [`BackupStep::Done`], also if it didn't work.
 */
export type BackupEvent = { step: BackupStep, 
/**
 * The one that is copied or restored.
 */
volume: string | null, 
/**
 * Those that were made, in the end.
 */
files: Array<string>, problem: ApiError | null, 
/**
 * How things are if there is a problem.
 */
after: AfterProblem | null, };

export type BackupStep = "waiting" | "checking" | "stopping" | "copying" | "restoring" | "starting" | "done";

export type AfterProblem = "asBefore" | "notWhole" | "notStarted" | "unknown";

/**
 * Containers to switch to another version.
 */
export type SwitchRequest = { switches: Array<Switch>, };

/**
 * If the tag is in an `.image`, this is for all who use that.
 */
export type Switch = { machine: string, 
/**
 * The container's.
 */
file: string, tag: string, 
/**
 * From the [`UpdateSuggestion`] that was looked at.
 */
hash: string, 
/**
 * The volumes to back up before. If that doesn't work it isn't switched.
 */
backup: Array<string>, };

/**
 * How far one of them is.
 */
export type SwitchEvent = { machine: string, file: string, step: SwitchStep, 
/**
 * Why it didn't get any further. Nothing more comes about it then.
 */
problem: ApiError | null, };

export type SwitchStep = "downloading" | "backingUp" | "saving" | "restarting" | "done";

export type SeriesCheck = { newest: string, 
/**
 * Whether both are the same image now. If not, nobody may look after the series.
 */
same: boolean, };

export type SetUpdateTimer = { on: boolean, };

/**
 * What is null stays as it is.
 */
export type WantedUpdates = { tag: string | null, auto: boolean | null, 
/**
 * Whether podman should wait for the health check.
 */
wait: boolean, };

/**
 * Like [`Suggestion`], but for this file, which can be that of an `.image`.
 */
export type UpdateSuggestion = { file: string, text: string, hash: string, suggested: string, };

/**
 * What systemd says about one unit, for whoever looks at it.
 */
export type UnitLook = { atBoot: AtBoot, 
/**
 * It's in its state since then, in milliseconds since 1970.
 */
since: number | null, 
/**
 * Why it failed, such as `exit-code`. Null if it didn't.
 */
result: string | null, 
/**
 * The last line of its own in the log, if it failed.
 */
said: string | null, };

export type AtBoot = "yes" | "no" | "withPod";

export type SetAtBoot = { on: boolean, };

/**
 * The service that podman made of a quadlet.
 */
export type Generated = { 
/**
 * Each file it's made of, below its path. Null if systemd has no such service.
 */
text: string | null, 
/**
 * What podman says about the quadlet then.
 */
said: Array<string>, };

/**
 * Something that happened on a machine.
 */
export type Happened = { 
/**
 * In milliseconds since 1970. The last time, if it was several.
 */
at: number, what: Happening, 
/**
 * The quadlet, or the folder that was synced.
 */
name: string, times: number, 
/**
 * Whether it was started again after it had failed.
 */
again: boolean, 
/**
 * Why it failed, the image it was updated to, or the first line of a commit.
 */
detail: string | null, };

export type Happening = "started" | "stopped" | "restarted" | "finished" | "failed" | "updated" | "wentBack" | "synced";

/**
 * Containers to get the newest build of their image for.
 */
export type RenewRequest = { units: Array<UnitName>, };

/**
 * How far one of them is.
 */
export type RenewEvent = { machine: string, file: string, step: RenewStep, 
/**
 * Why it didn't get any further. Nothing more comes about it then.
 */
problem: ApiError | null, };

/**
 * The first two are on the way, the others are how it ended.
 */
export type RenewStep = "downloading" | "restarting" | "updated" | "ready" | "nothingNew";

/**
 * What sooth 1 went by on a machine and nothing does now, until someone sets it up again.
 */
export type FromV1 = { ports: Array<OldPort>, syncs: Array<OldSync>, };

/**
 * A port that a container was said to answer on.
 */
export type OldPort = { file: string, 
/**
 * Such as `80/tcp`.
 */
port: string, };

/**
 * A folder that sooth 1 brought up to date from git.
 */
export type OldSync = { folder: string, remote: string, branch: string | null, };

/**
 * How sooth itself is set up.
 */
export type Settings = { version: string, 
/**
 * Its `config.toml`.
 */
config: string, 
/**
 * Where it listens.
 */
address: string, 
/**
 * This machine's quadlet folder, if it isn't the usual one.
 */
quadlets: string | null, 
/**
 * How long a login lasts without being used, in seconds.
 */
idle: number, 
/**
 * Whether browsers send the login over HTTPS only.
 */
secure: boolean, 
/**
 * For so many hours sooth goes by what a registry has said.
 */
checkHours: number, author: Author, 
/**
 * Whether `author` is sooth's own setting, and not that of git.
 */
ownAuthor: boolean, };

/**
 * Who commits are made as.
 */
export type Author = { name: string, email: string, };

/**
 * Null is what git has.
 */
export type SetAuthor = { author: Author | null, };

export type SetChecks = { hours: number, };

export type SetPassword = { 
/**
 * The one it is now.
 */
old: string, new: string, };
