# sooth v2 plan

Based on `main` at 1.1.1 (`294a2f4`). The existing v2 branches were not read.

## 1. What v2 is

A dashboard for the podman quadlets on one or more machines. It edits quadlet
files, drives systemd and talks to podman and git. It holds nothing the
containers need: stop or uninstall sooth and every machine keeps running,
syncing and updating.

### Decisions

| Topic | Decision |
|---|---|
| Other machines | SSH, nothing installed on them |
| Git | Optional, per folder |
| Image tags | Series tags (`postgres:16`), updated by `podman auto-update`; major versions switched in sooth |
| Minimum versions | Podman 5.4, systemd 257 (Debian 13) |
| Scope | Rootless only |
| Frontend | Svelte 5 with TypeScript, embedded in the Rust binary |
| Quadlet view | The file itself, read-only until **Edit** is pressed |

### Assumed, not yet confirmed

- **A1.** Git syncs run from a small `sooth-sync` image that we publish.
  Alternative: a script using each machine's own `git`.
- **A2.** v1 users get a one-time `sooth migrate` command that shows a diff
  before it changes anything. Alternative: a clean start.

### Not in v2.0

Rootful units, multiple users or roles, editing compose files, a plugin
system, metrics history.

## 2. Rules

Any change that breaks one of these is wrong, however convenient.

1. **Disk and systemd are the truth.** sooth's memory is a copy that can be
   rebuilt at any moment.
2. **The delete test.** Deleting sooth's binary, config and cache must not
   change what any container does, now or after a reboot.
3. **No accidental edits.** A file changes only after an explicit unlock or
   action, and after its diff has been shown.
4. **Text is preserved.** An edit touches the lines it needs. Comments, order
   and blank lines elsewhere stay byte for byte.
5. **Never overwrite blindly.** Every write states the version it was based on
   and is refused if the file has changed since.
6. **One machine is not special.** Local and remote go through the same code.

## 3. Where information lives

| Information | v1 | v2 |
|---|---|---|
| Pod port served by a member | `.sooth/port-notes.toml` | `ExposeHostPort=` in the member |
| Ports of a `Network=host` container | `.sooth/port-notes.toml` | `ExposeHostPort=` in the container |
| Git sync settings | `config.toml` | A sync quadlet and timer per folder |
| Update policy | Quadlet, plus sooth's tag check | The tag itself and `AutoUpdate=registry` |
| Container env files | `env/<name>.env` | Next to the quadlet, `EnvironmentFile=./<name>.env`; existing paths keep working |
| Host variables | `environment.d` | Unchanged |
| Secrets, registry logins | podman | Unchanged |
| Metadata podman has no key for | none | `[X-Sooth]` section, only if it is purely for display |
| Machine list, login, listen address, GitHub push token | `config.toml` | `config.toml`; SSH details stay in `~/.ssh/config` |

`[X-Sooth]` passes through podman's generator untouched. An unknown key in
`[Container]` makes the generator reject the file, so never add one there.

## 4. Architecture

```text
 browser (Svelte) <- JSON + live events -> sooth server
                                             |- machine model: "local" - local transport
                                             |- machine model: "nas"   - ssh transport -> systemd, podman, files
                                             `- machine model: "pi"    - ssh transport

 each machine, with or without sooth:
   systemd --user -- quadlets
                  |- podman-auto-update.timer
                  |- media-sync.timer -> media-sync.container (sooth-sync)
                  `- sooth-alert@.service
```

### 4.1 Workspace

| Crate | Contains | May depend on |
|---|---|---|
| `crates/quadlet` | Parsing, editing, references, ports, version tags, naming. No I/O, no async | nothing of ours |
| `crates/host` | Transport, systemd, podman, files, journal, the live model | `quadlet` |
| `crates/sync` | Git update and applying it to running units; the `sooth-sync` binary | `quadlet`, `host` |
| `crates/server` | HTTP API, login, config, self-update, embedded UI; the `sooth` binary | all |
| `web/` | Svelte app | generated types only |

### 4.2 Transport

The only thing that differs between machines is how bytes get there, so that is
the only place with two implementations. systemd, podman and file code are
written once on top.

```rust
pub enum Transport { Local(Local), Ssh(Ssh) }

impl Transport {
    async fn bus(&self) -> Result<zbus::Connection>;
    async fn run(&self, cmd: Cmd) -> Result<Output>;       // always has a timeout
    async fn stream(&self, cmd: Cmd) -> Result<Lines>;     // journalctl -f
}
```

SSH rules:

- Use the system `ssh`, so `~/.ssh/config`, agents and jump hosts just work.
  Set `BatchMode=yes`, keep-alives and connection sharing (`ControlMaster`).
- D-Bus: `exec systemd-stdio-bridge -p unix:path=$XDG_RUNTIME_DIR/bus`. Pass the
  path explicitly: up to systemd 257, `--user` alone connects to the *system*
  bus. Build the address with `zbus`'s `Unixexec::new`; the string form did not
  decode percent-escaped arguments.
- Commands: the remote command line is always the constant `exec sh -s`. The
  script and its arguments go over stdin, so the remote login shell (fish, for
  example) never parses our quoting. One tested function quotes arguments.
- Secret values go over stdin only: never in arguments, files or logs.
- Host keys are never accepted silently. An unknown key is shown with its
  fingerprint for the user to accept.

### 4.3 Live model

One task per machine owns its state. Nothing else changes it.

```rust
pub struct Machine { id: MachineId, state: LinkState, units: BTreeMap<FileName, Unit>, rev: u64 }
pub enum LinkState { Connecting, Online, Offline { since: SystemTime, reason: String } }
```

- **On connect:** read all quadlets in one round trip (`tar` of the quadlet
  directory), and all unit states with one `ListUnitsByPatterns` call.
- **Afterwards:** systemd signals update single units. File changes come from
  inotify locally. Remotely, compare names, sizes and times every 10 s while
  someone is watching that machine, and every 5 min otherwise.
- **To browsers:** one event stream. It sends a snapshot, then changes numbered
  by `rev`. A browser that misses a number asks for a new snapshot.
- **Page loads never contact a machine.** They read the model.
- **Offline machines** keep their last known state, marked as old. Actions on
  them are refused, not queued.

Measured with a stand-in for systemd, 50 units and a simulated 30 ms round
trip: v1's one-by-one approach takes 3.3 s, one list call takes 33 ms.

### 4.4 Writing a file

Every change takes this path, whether from the editor, a button or an update:

1. `quadlet` produces the new text.
2. **Check.** Stage a copy of the machine's quadlet tree, including drop-ins, in
   a temporary directory with the change applied. Run the generator there with
   `QUADLET_UNIT_DIRS`. Report only messages about the changed files. (v1 checks
   the old files on disk, so one broken quadlet blocks every save.)
3. **Show the diff** and any warnings. The user confirms.
4. **Write atomically** if the file's hash still matches; otherwise return a
   conflict with both versions.
5. **Reload** systemd and confirm the unit loaded.
6. **Offer a restart** if the unit is running. Never restart unasked.

In a git folder, step 4 is a commit and push instead (section 5.2).

### 4.5 API

JSON under `/api`. Types are defined in Rust and generated for TypeScript; CI
fails if the generated file is out of date.

| Route | Purpose |
|---|---|
| `GET /api/events` | Snapshot, then changes, for all machines |
| `GET /api/machines/{m}/units/{file}` | Text, hash, drop-ins, generated service |
| `POST .../units/{file}/check` | Validate and return the diff |
| `PUT .../units/{file}` | Write, with the base hash |
| `POST .../units/{file}/actions` | `start`, `stop`, `restart` |
| `POST /api/actions` | The same action on several units |
| `GET .../units/{file}/logs` | Log stream |
| `GET /api/updates`, `POST /api/updates/switch` | Update list, change a tag |
| `.../machines/{m}/{secrets,registries,environment,syncs}` | Host pages |

Errors share one shape: `{ code, message, details }`. State-changing requests
need the session cookie (`HttpOnly`, `SameSite=Strict`), a JSON content type
and a CSRF header.

## 5. Features

### 5.1 Unit page and edit lock

Tabs: **Quadlet**, **Drop-ins**, **Generated service**, **Logs**, and **History**
for git folders.

- The file opens read-only, always. **Edit** unlocks this file only. In a git
  folder the button says **Edit and commit**.
- While unlocked, the editor has a visible border and an "Editing" label. Saving
  shows the diff. Leaving with unsaved changes asks first. Saving locks again.
- If the file changes on disk while being edited, say so and offer a comparison.
- Buttons that change the file (autostart, auto-update, version, folder) show
  the same diff first.
- Editor help: key completion and descriptions, links on references such as
  `pg.volume`, errors on the right line. Offer only keys the machine's podman
  supports; 5.4 lacks some that 6.x has.
- Start, stop, restart and logs work while locked.

### 5.2 Git folders

**On the machine.** Two files outside the synced folder, so a sync can never
delete itself:

```ini
# ~/.config/containers/systemd/sooth/media-sync.container
[Unit]
Description=Sync the media folder from git

[Container]
Image=ghcr.io/razmag/sooth-sync:2
# The timer starts it fresh each run, and podman auto-update skips
# containers that aren't running.
Pull=newer
Environment=SYNC_REMOTE=git@github.com:me/homelab.git
Environment=SYNC_BRANCH=main
Environment=SYNC_PATH=machines/nas/media
Environment=SYNC_FOLDER=media
Secret=media-deploy-key,type=mount
Volume=%E/containers/systemd:/quadlets
Volume=%S/sooth-sync:/state
Volume=%t/bus:/run/user-bus
UserNS=keep-id
SecurityLabelDisable=true

[Service]
Type=oneshot
ExecStartPre=/usr/bin/mkdir -p %S/sooth-sync
```

```ini
# ~/.config/systemd/user/media-sync.timer
[Timer]
OnCalendar=*:0/5
RandomizedDelaySec=30
Persistent=true

[Install]
WantedBy=timers.target
```

`UserNS=keep-id` matters: without it the process claims to be root while the
socket sees the real user, and D-Bus refuses the login. The checkout lives in
`~/.local/state/sooth-sync`, with a symlink in the quadlet folder pointing at
`SYNC_PATH`, so one repository can serve several machines and shared folders.

`sooth-sync` keeps v1's order: work out the changes, stop units about to be
removed **before** the files move, update, reload, then restart changed and
start added ones. It refuses to overwrite local edits and exits with an error,
which the sync card and any alert will show.

**Editing.**

1. sooth keeps its own clone in `~/.cache/sooth`, which can be deleted freely.
2. Save commits there with an editable message and pushes. Only sooth needs push
   access.
3. If the push is refused, rebase once. If that conflicts, show both sides. Never
   force-push.
4. sooth starts the sync service on every machine using that folder and shows
   each result. No machine changes until the push has succeeded.

**Edits made on the machine** show as "changed on nas", with **Commit** or
**Discard**.

### 5.3 Updates

`podman auto-update` compares the image behind the *same* tag. It never moves
`16.4` to `16.5`, but `postgres:16` follows 16.x.

- **Follow a series.** From `16.4`, suggest `16`; from `1.25.3-alpine`, suggest
  `1.25-alpine` or `1-alpine`. Offer only tags the registry has. Then set
  `AutoUpdate=registry`.
- **Let podman do it.** sooth enables each machine's `podman-auto-update.timer`
  and shows its last run and what is pending.
- **Major versions** appear on the Updates page, grouped by image across
  machines, with a release link when the image provides one. **Switch** edits the
  tag through section 4.4, and pulls the new image before restarting.
- **Volume backup** is offered before a major switch. It stops the unit, exports
  its volumes and says where they are.
- **Rollback.** Podman restores the old image if the restart fails. Suggest
  `HealthCmd=` with `Notify=healthy`, so an app that starts but does not work
  also counts as failed.
- Show the version actually running, from the image's labels or by matching its
  digest. Say "unknown" rather than guess.
- Images with no series tag stay pinned and get manual suggestions. `latest` gets
  a warning that major versions arrive unattended.
- Each tag check runs on a machine that uses the image, since that is where the
  registry login is. Results are kept in memory only.
- In a git folder, Switch is a commit. v1 refused it.

### 5.4 Interface

Four entries in the sidebar: **Apps**, **Updates**, **Machines**, **Settings**.

- **Apps:** one list for all machines. Group by folder, pod or machine; a folder
  is an app. Filter by text, machine, kind, failed, update available or changed.
  Filters live in the URL.
- **Rows** are one line: status, name, machine, short image and tag, ports, CPU,
  memory, badges. Full values on hover.
- **Selection** gives start, stop, restart and update for many units, with a
  result for each.
- **Side panel** opens a unit without losing the list; it can be opened as a page.
- **Volumes, networks, images and ports** are filters on this list, including
  port conflicts per machine.
- **Machines:** one page each for connection, versions, secrets, registries,
  environment, syncs and timers.
- **Ctrl+K** jumps to any unit, machine or action. Arrow keys move through lists.
- Works on a phone, in light and dark, by keyboard and with a screen reader.
  Status is never shown by colour alone.

CPU and memory come from systemd's own accounting. Fetch them only for visible
rows, and only while the page is open.

### 5.5 More from systemd

- **Alerts without sooth:** a `sooth-alert@.service` that posts to a webhook or
  ntfy, connected through `OnFailure=` in a `container.d/` drop-in.
- **Machine defaults:** edit `container.d/` drop-ins as "applies to every
  container on this machine".
- **sooth's own tokens:** `systemd-creds` user credentials.
- **Timers:** list each machine's timers with last and next run.

## 6. Code standards

### Rust

- **Lossless quadlet type.** Parse once into lines that remember their text, with
  typed reads and `set`, `add` and `remove`. It replaces v1's separate patchers
  (`iniedit`, `containerref`, `autoupdate`, `install`, `envfile`).
- **Types over strings:** `FileName`, `ServiceName`, `MachineId`, `FolderPath`,
  `ImageRef`. Convert at the edges and pass typed values inside.
- **Make bad states impossible:** enums with data rather than flags plus options.
- **Never block the runtime.** No `std::fs` or `std::process` in async code. v1
  does both in request handlers.
- **Every external call has a timeout.** Every spawned task has an owner and
  stops on shutdown (`TaskTracker`, `CancellationToken`).
- **Do things together.** Independent calls run concurrently, with a limit.
- **Borrow by default.** No cloning whole unit lists per request. Share snapshots
  with `Arc`.
- **Errors:** `thiserror` in libraries, one conversion to HTTP in `server`. Keep
  v1's ban on `unwrap` and `expect`.
- **Abstractions need two users.** Traits only where a second implementation
  exists or tests need one.
- **Size:** a file near 500 lines without tests is a sign to split. v1's pod
  handler reached 1,239.
- **Comments** say why. Architecture notes stay in `AGENTS.md`.

### Svelte

- TypeScript strict; `svelte-check` with `@sveltejs/ts-content-mapper`, which
  TypeScript 7 needs.
- State in small classes using `$state` and `$derived`. `$effect` only to reach
  something outside Svelte, never to copy one state into another.
- API client, event stream and editor setup are plain TypeScript, with no Svelte
  imports.
- Components from Bits UI, styled with Tailwind using v1's colour tokens.
- Plain Vite, not SvelteKit: the server is Rust, and there is nothing to
  pre-render.

### Limits, checked in CI

| Limit | Value |
|---|---|
| JavaScript on first load, gzip | 80 KB |
| Code editor (about 123 KB), loaded when first opened | 140 KB |
| systemd calls to read all unit states | 1 per machine |
| Machine contacts during a page load | 0 |
| Filtering 1,500 units | under 100 ms |

The prototype's framework and dialog code came to 37 KB, and filtering 1,500
rows took 77 ms.

## 7. Tests

| Level | What | Where |
|---|---|---|
| Unit | `quadlet`: v1's tests, plus property tests that an unchanged file round-trips exactly and an edit changes only its lines | Every push |
| Fakes | Model, write path and sync against recorded systemd calls (v1's `FakeUnits` idea) | Every push |
| Real machine | Debian 13 with Podman 5.4, over local and SSH: create, edit, start, fail, remove, disconnect, reconnect | Every pull request |
| Newest podman | The same tests on the latest release | Weekly |
| Browser | Edit lock, conflict, bulk action, reconnect (Playwright) | Every pull request |
| Delete test | Remove sooth, reboot, check everything still runs, syncs and updates | Before each release |

## 8. Phases

Each phase ends usable and with its checks passing. Work happens on one
long-lived branch; `main` keeps taking v1 fixes until phase 7.

### Phase 0: prove the risky parts

Throwaway code. Each answer is written into this file.

- [ ] SSH and D-Bus to a real Debian 13 machine: status, start, signals, a
      dropped connection, a reboot. So far tested only against a stand-in.
- [ ] `sooth-sync` in a rootless container reaching the user bus with `keep-id`,
      with and without SELinux.
- [ ] A symlinked quadlet folder on Podman 5.4: loading, reboot, relative paths.
- [ ] `ExposeHostPort=` on pod members and `Network=host` containers starts
      cleanly. The generator accepts it; actually running it is untested.
- [ ] `podman auto-update` with a series tag, `Notify=healthy` and a broken image
      rolls back.

**Done when** all five have an answer. If one fails, change sections 4 and 5
before going on.

### Phase 1: foundations

- [ ] Workspace, crates, CI, generated types, size limits.
- [ ] `quadlet`: the lossless type; port naming, references, ports, version tags
      and their tests.
- [ ] `host`: both transports, systemd, files, podman, journal.
- [ ] Live model, event stream, login, API errors.
- [ ] Svelte shell: navigation, theme, connection state.

**Done when** the app lists units from one local and one SSH machine, live, and
survives the SSH machine rebooting.

### Phase 2: daily use

- [ ] Apps list: grouping, filters, selection, bulk actions, CPU and memory.
- [ ] Unit page with the edit lock, diff, conflicts and editor help.
- [ ] The write path from section 4.4, including the staged check.
- [ ] Create, delete, move, folders, env files, drop-ins, live logs.
- [ ] Ctrl+K, keyboard use, phone layout.

**Done when** you can manage your own machines with it instead of v1, without git
or updates.

### Phase 3: machines and host pages

- [ ] Add, test and remove machines; host key confirmation; clear help when
      linger, podman or SSH is missing.
- [ ] Secrets, registries and environment per machine.
- [ ] Ports with conflicts; timers; machine defaults; alerts.

**Done when** v1's host pages work for every machine.

### Phase 4: updates

- [ ] Series suggestions, auto-update timer control, pending and last results.
- [ ] Updates page, Switch, volume backup, running version, health check hint.

**Done when** a patch update arrives with sooth stopped, and a major switch works
across two machines.

### Phase 5: git

- [ ] `sooth-sync` binary, image and publishing; quadlet and timer setup.
- [ ] Edit, commit, push, apply; conflicts; changes made on a machine; history.
- [ ] One repository serving several machines.

**Done when** an edit in sooth reaches two machines through git, and a push from
elsewhere arrives with sooth stopped.

### Phase 6: migration

- [ ] `sooth migrate`, a dry run unless given `--apply`: port notes to
      `ExposeHostPort=`, each `[[git_syncs]]` entry to a sync quadlet and timer.
      Back up first; safe to run twice.
- [ ] Units in git folders need a commit for their port keys. Say so, don't edit
      the checkout.
- [ ] Update `install.sh` to install v2 and offer the migration.
- [ ] Protect v1 installs before **any** v2 release, betas included. v1 installs
      the newest release of any major version and does not see GitHub's
      prerelease flag, so `Auto` mode would take a beta. It accepts any file
      whose name contains the target triple, or both the architecture and
      `linux`. Name v2's files `sooth2-amd64` and `sooth2-arm64`, which match
      neither, and test that against v1's updater. Also ship a 1.x that stays on
      1.x and links to the migration guide.

**Done when** a real v1 setup migrates, and running it again changes nothing.

### Phase 7: release

- [ ] Delete test, accessibility check, README, screenshots, new `AGENTS.md`,
      changelog.
- [ ] Beta on your own machines, then 2.0.

## 9. What happens to v1's code

| v1 | v2 |
|---|---|
| `quadlet/{parser,naming,refs,ports,versiontag}` | Port to `crates/quadlet` with tests |
| `quadlet/{iniedit,containerref,autoupdate,install,envfile}` | Replace with the lossless type; keep their tests as cases |
| `quadlet/gitsync/{git,units}` | Port to `crates/sync` |
| `quadlet/gitsync/manager` | Drop: systemd timers do the polling |
| `quadlet/{discovery,writer}`, `systemd/*` | Rewrite on the transport and live model |
| `secrets`, `registries`, `hostenv`, `journal`, `imageinfo` | Port onto the transport |
| `imagetags`, `selfupdate`, `auth` | Port, simplify |
| `quadlet/portnotes` | Drop; read only by `migrate` |
| `web/*`, `frontend/*` | Replace |

Leaves the interface: drag-and-drop filing (use Move or a bulk move), the pod
picker page (use pod and container templates in **New**), and the separate
Volumes, Networks, Images and Ports pages (use filters).

## 10. Risks

| Risk | Response |
|---|---|
| The rewrite stalls halfway | Phase 2 must be good enough for daily use; everything after it adds to a working tool |
| One login now controls every machine | Local-only by default as today, a clear warning when exposed without TLS, SSH keys never leave `~/.ssh`, limit login attempts |
| The sync container can control all user services through the bus | Same power v1 already has. Publish signed images, pin the major version, document it |
| Automatic updates break an app | Health checks with rollback, volume backup, and per-unit opt-out |
| Slow or sleeping machines | Every call has a timeout; one machine never delays another |
| v1 machines install v2 by themselves | Different download names from the first beta on (phase 6) |
| Podman and systemd differ between machines | Detect versions on connect and hide what isn't supported |

## 11. Open questions

1. A1: is the `sooth-sync` image acceptable?
2. A2: do you want the migration command?
3. Which branch should v2 live on, given that other v2 branches exist?
4. Should syncing default to every 5 minutes? v1 checks every minute; with v2,
   edits made in sooth apply at once either way.
