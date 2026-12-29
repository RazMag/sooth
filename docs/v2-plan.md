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
| Git sync | A small `sooth-sync` image we publish, run by a quadlet and a timer, every 5 minutes by default |
| Moving from v1 | A written guide for users; no migration command |
| Branch | `v2-small`, from `main` |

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
| Machine list, login, listen address | `config.toml` | `config.toml`, where sooth changes only `[[machines]]` and `backup_dir`; SSH details stay in `~/.ssh/config` |
| Login for pushing to git | `github_token` in `config.toml` | Whatever git does for the user sooth runs as, or a key or token for one repository in `git/` beside `config.toml` |
| Backup folder, if not `~/sooth-backups` | none | `config.toml`: `backups` of a machine, `backup_dir` for the one sooth runs on |
| Volume backups | none | Plain `.tar` files in that folder |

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
pub enum Transport { Local, Ssh(Arc<Ssh>) }

impl Transport {
    async fn bus(&self) -> Result<Bus>;                    // Bus::lost() says why it ended
    async fn run(&self, cmd: Cmd) -> Result<Output>;       // always has a timeout
    async fn stream(&self, cmd: Cmd) -> Result<Lines>;     // journalctl -f
}
```

SSH rules:

- Use the system `ssh`, so `~/.ssh/config`, agents and jump hosts just work.
  Set `BatchMode=yes`, keep-alives and connection sharing (`ControlMaster`).
- D-Bus: `exec systemd-stdio-bridge -p unix:path=$XDG_RUNTIME_DIR/bus`. Pass the
  path explicitly: up to systemd 257, `--user` alone connects to the *system*
  bus. We start this `ssh` ourselves and hand `zbus` a socket: `zbus` can start
  it too, but then its stderr is lost.
- Commands: the remote command line is always the constant `exec sh -s`, and
  this machine uses `sh -s` too. The
  script and its arguments go over stdin, so the remote login shell (fish, for
  example) never parses our quoting. One tested function quotes arguments. The
  script is wrapped in braces, so one that arrives cut off runs nothing.
- Secret values go over stdin only: never in arguments, files or logs.
- Capture `ssh`'s stderr. When `ssh` itself fails, D-Bus only reports "Unexpected EOF
  during handshake"; the real reason (timed out, reset, wrong key) is on stderr.
- Host keys are never accepted silently. An unknown key is shown with its
  fingerprint for the user to accept, and is then added to `~/.ssh/known_hosts` as
  `ssh` would do it. `ssh` also fetches it, because `ssh-keyscan` knows nothing of
  `~/.ssh/config`. A changed key is never replaced: `ssh` says how to remove the old
  one, and afterwards it's an unknown key like any other.

### 4.3 Live model

One task per machine owns its state. Nothing else changes it.

```rust
pub struct Snapshot { rev: u64, link: LinkState, facts, units: BTreeMap<FileName, LiveUnit>, folder }
pub enum LinkState { Connecting, Online, Offline { since: SystemTime, why: Arc<Error> } }
```

A machine doesn't know its own id; the server keeps them by id.

- **On connect:** read all quadlets in one round trip (`tar` of the quadlet
  directory), and all unit states with one `ListUnitsByNames` call, using the service
  names worked out from the files. Not `ListUnitsByPatterns`: it leaves out units
  systemd hasn't loaded, such as a stopped container that nothing refers to.
  Leave out templates (`web@.container`): one makes systemd refuse the whole call.
- **Afterwards:** systemd signals update single units. File changes come from
  inotify locally. Remotely, compare names, sizes and times every 10 s while
  someone is watching that machine, and every 5 min otherwise.
- **To browsers:** one event stream. It sends a snapshot, then changes numbered
  by `rev`. Each change is worked out from the last snapshot that browser was sent, so
  a slow one gets several changes as one and never misses any. One that reconnects gets
  a new snapshot.
- **After a lost connection**, read everything again: signals sent meanwhile are gone.
  Try after 2 s, then less often, up to every 15 s, for ever. After a refused login
  wait 1 to 5 minutes, so that a server that locks out repeated failures isn't provoked.
  Don't try again by itself when only a person can solve it: a program that isn't
  installed, an unknown or a changed key. These and a refused login get a **Try again**
  button. Opening the page tries at once, unless it's about a login or a key.
- **Two files with one name:** podman uses the first in the order of the folders and
  ignores the rest, so the model lists those separately.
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
   the old files on disk, so one broken quadlet blocks every save.) Two kinds of
   mistake differ a lot:
   - An unknown key or a missing reference loses that one unit.
   - A line that isn't `Key=Value`, a section or a comment makes podman drop **every
     quadlet in the same folder**, in 5.4 and 6.2 alike. Refuse to write such a
     file, and if one is already there, say which other units it takes down.
3. **Show the diff** and any warnings. The user confirms.
4. **Write atomically** if the file's hash still matches; otherwise return a
   conflict with both versions.
5. **Reload** systemd and confirm the unit loaded.
6. **Offer a restart** if the unit is running. Never restart unasked. A start job that
   ends as "done" is not proof: a container that exits straight away reports it too, so
   read the unit's state afterwards.

In a git folder, step 4 is a commit and push instead (section 5.2). The same routes do
that: with a `message` the change becomes a commit, and the answer is `{ commit }`. Without
one, a change in such a folder is refused.

### 4.5 API

JSON under `/api`. Types are defined in Rust and generated for TypeScript; CI
fails if the generated file is out of date.

| Route | Purpose |
|---|---|
| `GET /api/events` | Snapshot, then changes, for all machines. Ends with the login |
| `GET`, `POST`, `DELETE /api/session` | Whether one is logged in; log in; log out |
| `GET /api/machines/{m}/units/{file}` | Text, its hash, the lines podman can't read, what it uses and what uses it, its drop-ins, and the files that are only about it. |
| `GET .../units/{file}/look` | What systemd says about it: whether it starts at boot, and if it failed, since when, why, and the last line of its log |
| `GET .../units/{file}/generated` | The service podman made of it, with drop-ins, or what podman says if there is none |
| `POST .../units/{file}/boot` | What the quadlet would be if it started at boot, or didn't. For the editor: writes nothing |
| `POST .../units/{file}/check` | What a text would do in place of the file, in another folder or in a new file: unreadable lines, podman's errors and warnings, services that would be gone or different. Writes nothing. The browser works out the diff |
| `PUT .../units/{file}` | Write, with the base hash, and reload systemd. `conflict` with the current text if the file has another hash, `unreadable` if podman couldn't read it, `notReloaded` if it's written but systemd still has the old one |
| `POST /api/machines/{m}/units/{file}/answers` | What a container's quadlet would be if it said that it answers on a port, or didn't. For the editor: writes nothing |
| `POST /api/machines/{m}/units` | Write a new quadlet. `exists` if the name, or the service it would make, is taken |
| `POST .../units/{file}/move` | Put it into another folder, with the files that are only about it. What runs isn't touched |
| `DELETE .../units/{file}` | With the hash: stop the service, remove the file, reload. `own` also removes the files that are only about it. `inUse` if another quadlet refers to it. 202 if it takes longer than 45 s |
| `GET`, `POST`, `DELETE .../units/{file}/env` | The env files of a container with their text, never kept by the browser; create the first one, with its line in the quadlet; take one out, and remove the file if no other container uses it |
| `GET /api/machines/{m}/timers` | The timers with their last and next run, read from systemd |
| `GET`, `PUT`, `DELETE /api/machines/{m}/alerts` | Whether the machine sends alerts and to which host, turning them on or sending them elsewhere, and turning them off. The address and the token never come back |
| `POST /api/machines/{m}/alerts/test` | Send a message now. An error is what `curl` said |
| `GET /api/machines/{m}/defaults` | The drop-ins that are about many quadlets, with their text. They are written like any other |
| `PUT`, `DELETE /api/machines/{m}/files`, `POST .../files/check` | The same for a drop-in or an env file as for a quadlet. Only drop-ins and env files that a container names, never another file |
| `POST /api/machines/{m}/folders/check`, `.../folders/move` | What another name or place for a folder would do; rename it. What runs isn't touched |
| `DELETE /api/machines/{m}/folders` | Remove an empty folder |
| `POST .../units/{file}/actions` | `start`, `stop`, `restart`. Answers when it's over: 204 if the unit is then well, `unitFailed` if not, 202 if it takes longer than 45 s |
| `POST /api/actions` | The same action on several units. Answers with a stream: the result of each as soon as it's over |
| `GET /api/machines/{m}/activity` | What happened in the last 7 days: read from the journal, podman's last update run and the syncs, and kept nowhere |
| `GET /api/machines/{m}/usage?file=…` | CPU time, memory and since when, for up to 200 units that are up. The browser works out the percentage from two answers |
| `POST /api/machines/{m}/retry` | Connect now. Answers when that has worked or failed. If it's connected, look again at what the machine has |
| `POST /api/ssh/test` | Whether sooth could work with a machine it doesn't have yet, and what is on it |
| `POST`, `PUT /api/ssh/key` | The key a machine shows; trust the one with this fingerprint |
| `POST /api/machines`, `DELETE /api/machines/{m}` | Add a machine to `config.toml`, whether or not it can be reached; forget it. Everyone's event stream then begins again with a snapshot |
| `POST /api/machines/{m}/linger` | Let its services run while nobody is logged in |
| `POST`, `PUT`, `DELETE /api/machines/{m}/secrets`, `POST .../secrets/value` | Add, replace or remove a secret; its value, never kept by the browser. Names are in the body, not in the address. `inUse` if a quadlet needs it |
| `POST`, `PUT`, `DELETE /api/machines/{m}/variables` | The same for a variable that sooth sets in `environment.d/50-sooth.conf`, never another one |
| `POST`, `DELETE /api/machines/{m}/registries` | Sign in to a registry, kept after a restart; sign out |
| `GET .../units/{file}/logs` | Log stream: the last 500 lines, then new ones. Says in the stream why it failed |
| `GET /api/machines/{m}/updates` | Podman's update timer, what its last run did, which containers have a new image, which series each could follow, which later versions there are, and what each runs now. Never waits for a registry: `checking` says that there is more to come |
| `GET`, `POST`, `DELETE /api/machines/{m}/backups`, `POST .../backups/restore` | The files in the backup folder; back up volumes; remove a file; put one back into its volume. Backing up and restoring answer with a stream of steps, and are finished if the browser leaves |
| `PUT /api/machines/{m}/backups/folder` | Another folder for a machine's backups, or the usual one |
| `GET /api/machines/{m}/volumes/{volume}/size` | How big a volume is. Reads all of it, so only for one that is looked at |
| `PUT /api/machines/{m}/updates/timer`, `POST .../updates/check`, `POST .../updates/run` | Turn podman's timer on or off; ask the registries again; update now. The last two go on in the background |
| `GET .../units/{file}/series?tag=…` | Whether that tag is the same image as the newest version it covers |
| `POST .../units/{file}/updates` | What a container's quadlet, or its `.image`, would be with another tag, or with automatic updates on or off. For the editor: writes nothing |
| `POST /api/updates/switch` | Another tag for containers on several machines: downloads the image, writes the file, restarts. If the file comes from git it's one commit, once all of them are prepared. An event stream says how far each one is |
| `POST /api/updates/renew` | The newest build of their images for several containers, without another tag. Restarts those that run an older one. An event stream says how far each one is |
| `GET /api/settings` | Sooth's version and how it is set up, without the password's hash |
| `PUT /api/settings/password`, `.../checks`, `.../author` | Another password, which logs out all other browsers; how old an answer of a registry may be; who commits are from. They count at once and are written to `config.toml`. Refused if a `SOOTH_` variable would win at the next start |
| `GET`, `POST /api/machines/{m}/syncs` | The folders that come from git, with the commit each is at and what went wrong; add one |
| `PUT`, `DELETE .../syncs/{file}`, `POST .../syncs/{file}/run` | Change a sync or its schedule; remove it, with its containers if wanted; sync now |
| `GET`, `POST .../syncs/{file}/edits` | What was changed on the machine, with both versions; commit or discard it. `conflict` if it isn't what was looked at any more |
| `GET`, `PUT .../syncs/{file}/access` | Whether sooth can push there; make a key for it, take a token, or forget them. The token never comes back |
| `POST /api/machines/{m}/commits/look` | A file as the repository has it now, whether sooth could push, and which other folders have the same file |
| `GET .../syncs/{file}/commits/{commit}` | How bringing that commit to this folder went. 202 if it takes longer than 45 s: ask again. A change to a file from git answers with the commit and all folders that get it |
| `GET .../units/{file}/history` | The commits that changed a quadlet, with the text before and after |
| `POST .../syncs/key` | The public half of a key that is a podman secret. Makes a new one if asked to. The other half never leaves the machine |

Errors share one shape: `{ code, message, details }`. State-changing requests
need the session cookie (`HttpOnly`, `SameSite=Strict`), a JSON content type
and a CSRF header, `x-sooth-csrf`, whose value doesn't matter: a page from elsewhere
can't send it. After five wrong passwords from one address, each further try has to
wait, up to a minute.

## 5. Features

### 5.1 Unit page and edit lock

Tabs: **Quadlet**, **Env file**, **Logs**, **Drop-ins**, **Generated**, and
**History** for git folders.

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
# The same paths inside as outside.
Environment=SYNC_QUADLETS=%E/containers/systemd
Environment=SYNC_STATE=%h/.local/state/sooth-sync
Volume=%E/containers/systemd:%E/containers/systemd
Volume=%h/.local/state/sooth-sync:%h/.local/state/sooth-sync
Environment=DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user-bus
Volume=%t/bus:/run/user-bus
# For ssh. For https it's a token, with target=git-token.
Secret=media-sync-key,type=mount,target=git-key
UserNS=keep-id
SecurityLabelDisable=true

[Service]
Type=oneshot
ExecStartPre=mkdir -p %h/.local/state/sooth-sync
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
socket sees the real user, and D-Bus refuses the login. The two folders have the same
path in the container as on the machine, because the link the sync makes, and the services
podman makes, name them. The checkout lives in
`~/.local/state/sooth-sync/<folder>/repo`, with a symlink in the quadlet folder pointing at
`SYNC_PATH`, so one repository can serve several machines and shared folders. A unit's
`SourcePath` then names the file in the checkout, not the one in the quadlet folder, so
compare resolved paths. The state folder isn't `%S`, because that means another folder
before systemd 254.

These two files are the only list of syncs. Any container with `SYNC_REMOTE` and
`SYNC_FOLDER` is one, also if someone wrote it by hand.

**In sooth** it's a tab of each machine. A key is made on the machine and kept there as a
podman secret; sooth shows the public half, to be added at the git server. Changing a sync
changes only these lines of its quadlet. Removing one leaves the checkout and the secret,
because containers may keep data in there; the folder and its containers go only if
asked to.

Podman makes secrets readable for everyone in the container, and `ssh` refuses a key like
that. So the sync gives it a copy of its own, in memory, for as long as it fetches.

The git server's key is accepted the first time and kept in `known_hosts` next to the
checkout. If it changes, the sync fails.

**What starts a sync.** The timer, sooth after a push, "Sync now", or
`systemctl --user start media-sync.service`. The sync quadlet has no `[Install]`
section; only the timer is enabled. The interval can be changed per folder.

**What a sync does.** `sooth-sync` talks to systemd through the mounted bus:

1. Refuse to go on if there are local edits, and record which files. Files that someone
   chose to discard, listed in `discard.json`, are put back first, if they are still what
   that person has seen.
2. Fetch, and list what changed, without touching the files.
3. **Check** the new version in a staged copy with the machine's own generator.
4. **Pull** images that changed or are new, while the old containers still run.
5. **Stop** removed units while their files still exist. After a reload, systemd
   no longer knows how to clean up their containers.
6. **Update** the files.
7. **Reload** systemd, always, if any quadlet or drop-in changed. Confirm that
   the changed units loaded; if not, put the old version back, reload, and start
   the units stopped in step 5 again.
8. **Restart** changed units that are running or failed, pods first. **Start** new
   ones that start at boot or belong to a running pod. Wait for each to finish
   starting, which with `Notify=healthy` means until its health check passes.

"Changed" is what podman makes of the files in step 3 compared with before, not the files
themselves: a comment or a move restarts nothing, and a drop-in for all containers
restarts them all. Podman writes some options, such as labels, in another order each time,
so the order is ignored where it doesn't matter. A file that a unit names, or that is in a
folder it mounts, counts as well.

Before step 5 the sync writes down what it's about to do. If it's interrupted, by a reboot
for example, the next run finishes that first. Files that somebody put into the checkout
are never overwritten: if the repository has one of the same name, the sync says so in
step 3. A branch that was rewritten on the server is followed, unless there are commits on
the machine that the server doesn't have.

Units stopped on purpose stay stopped. Volumes and networks are left alone. Any
failure in these steps makes the sync service fail, so the sync card and alerts
show it.

**A bad commit is tried once, not every 5 minutes.** The sync records its last
failure (commit, step, reason) next to the checkout in `~/.local/state/sooth-sync`:

| Failure | Next timer runs |
|---|---|
| Commit rejected in step 3, or undone in steps 5 to 7 | Fetch only, and skip that commit until a new one arrives or someone presses "Sync now" |
| Temporary: network, registry, a failed pull | Try again; nothing has been touched yet |
| A unit fails to start in step 8 | Nothing to do: the files are in place and the unit itself shows as failed. Not undone, not restarted again |

**A failed health check after a git change is not undone, only alerted.** The old
version may not be able to read data the new one has already changed. The user
pushes a fix or reverts the commit. Podman's own image updates are different: they
go back by themselves (section 5.3).

Alerts fire once per failure, not once per run: a repeat of the recorded failure
logs a line and exits successfully. A failure to fetch is recorded beside one about a
commit, so that a bad commit isn't tried again after the network was down. The sync card
reads the record (`failures.json`, and `state.json` with the commit it is at), so it keeps
showing the problem until a sync succeeds. Deleting the record is safe and costs
one more attempt.

Steps 5 to 8 port v1's tested logic, with these gaps closed:

| v1 | v2 |
|---|---|
| Restarts only when a quadlet or drop-in changed | Also when a file the unit references changed, such as an env or config file |
| Leaves the reload after a removal to the dashboard | Reloads itself |
| Images download during the restart: downtime, and a 90 s limit | Pulled beforehand |
| A broken quadlet makes its service vanish at the reload | Checked first, and undone if it still fails |
| Failed restarts are only logged | The sync fails |

The container has no podman. Steps 3 and 4 ask systemd, over the bus, to run the
machine's own generator and `podman pull` as short transient units
(`StartTransientUnit`). What they say, and their exit code, goes into files in
`~/.local/state/sooth-sync` that the container reads. With `CollectMode` systemd forgets
also those that failed. An image is downloaded beforehand only if the machine doesn't have
it, as podman would do it at the start. Bus access also means the sync can run commands as the
user, so the guide says to protect the branch it follows.

**Editing.**

1. sooth keeps its own clone of each repository in `~/.cache/sooth/git`, which can be
   deleted freely. It's bare: a commit is made from the changed files alone.
2. Save commits there with an editable message and pushes. Only sooth needs push
   access. It's asked for when the file is unlocked, not after the work is done.
3. If someone else has pushed, the change is made again on top of theirs, up to three
   times. If they have changed the same file, that's a conflict and both versions are
   shown. Lines are never merged, and nothing is ever forced.
4. sooth has every machine that uses the file sync, all at the same time, and shows how
   that went on each. No machine changes until the push has succeeded. The review says
   beforehand who changes too. Seen while building it:
   - It's the same repository if server and path are the same, whether the address is one
     for SSH or for HTTPS, and with or without `.git`. The branch has to be the same too.
   - A folder uses a file if it's in there or behind one of its links, such as
     `../shared/web.container`. Deleting or moving a link is only about the link.
   - A folder that is only synced when someone asks isn't synced for this either. Only the
     one where the edit was made is.
   - A machine that is offline gets the commit with its own timer, once it's running.
5. systemd ignores a start request while that sync is already running, and the
   running one may have fetched before the push. So sooth waits for it to finish,
   compares the machine's commit with the pushed one, and starts it again if they
   differ.

An env file is committed if it's in the repository. If not, it's only on the machine and
written there as in any other folder, because it may hold passwords. A quadlet can be moved
within its synced folder, not into or out of it.

**Logging in.** Git does for sooth what it does for the user it runs as. For a repository
where that isn't enough, sooth makes a key or takes a token, just for this repository, in
`git/` beside `config.toml` (mode 600). The key's public half goes to the git server, with
write access. This isn't the machine's own key, which only has to read.

**Edits made on the machine** show at the sync, with both versions, and **Commit** or
**Discard**. Only what somebody has looked at is committed or discarded.

### 5.3 Updates

`podman auto-update` compares the image behind the *same* tag. It never moves
`16.4` to `16.5`, but `postgres:16` follows 16.x.

- **Follow a series.** From `16.4`, suggest `16`; from `1.25.3-alpine`, suggest
  `1.25-alpine` or `1-alpine`. Offer only tags the registry has. Then set
  `AutoUpdate=registry`. Seen while building it:
  - With `AutoUpdate=registry` podman refuses to start a container whose image has a
    short name, so sooth writes the full one.
  - Some projects have a short tag that they stopped moving. So sooth compares it with
    the newest version it covers, and says if they differ.
  - The tag can be in an `.image` that several containers use. Then that file changes.
  - `AutoUpdate=` counts only from the next restart on, because podman notes it down
    when it makes the container.
- **Let podman do it.** sooth enables each machine's `podman-auto-update.timer`
  and shows its last run and what is pending. Podman leaves out containers that aren't
  running. If the timer is on for every user of a machine, turning it off takes a mask.
- **Major versions** appear on the Updates page, grouped by image across
  machines, with a release link when the image provides one. **Switch** edits the
  tag through section 4.4, and pulls the new image before restarting. Seen while
  building it:
  - Offered is the newest of each later major version, and always the next one, since some
    apps can't skip any. The same number of parts and the same ending as the tag has now
    are needed, so tags like `20261227` don't count as versions after `3`.
  - A tag that no series goes on from also gets the later versions of its own major one.
  - Containers on several machines are switched at the same time, those of one machine
    one after the other. If the download fails nothing is changed.
  - If the file comes from git, the other machines that use it switch with the same commit.
    So all that were chosen download and back up first. If one of them can't, none is
    switched. Those that weren't chosen switch too, without a backup, and the dialog says so.
  - Labels can hold any address, so only repositories on known sites become a link to
    their releases. Otherwise the link goes to the image's page at its registry.
- **Volume backup** is offered before a major switch, and available for any volume at
  any time. It stops every running container that uses the volume, runs `podman volume
  export`, and starts them again, with whatever went down with them.
  - The machine does all of it by itself, in one script that systemd runs, so the
    containers come up again even if sooth or the connection is gone meanwhile. Only one
    runs at a time on each machine.
  - Who uses it is found in the quadlets and by asking podman. A running container that
    systemd doesn't know can't be started again, so with one of those nothing is done.
  - Files go to `~/sooth-backups` on the machine that has the volume, named
    `<volume>-<date>-<time>.tar`. Each machine can use another folder, such as a second
    disk or a network drive. Only the user can read them. A chosen folder that is gone
    isn't made again: its disk may not be connected.
  - Check first that the folder can be written and has room. Write to a temporary name
    and rename when complete, so a broken copy never looks like a backup. If the backup
    fails, the switch doesn't happen.
  - sooth keeps no list: the files are the list. It never deletes one by itself, and
    shows how much space they use.
  - **Restore** stops the containers, empties the volume and imports the file. That the
    file is whole is checked before. If it goes wrong after the volume was emptied, the
    containers stay stopped, so that none starts with half of its data.
    `podman volume import` merges into what is there, so emptying matters. It offers a
    backup of the current contents first.
  - This is for undoing an update. On the same disk it is no replacement for regular
    backups, and the interface says so.
- **Rollback.** Podman restores the old image if the restart fails. Suggest
  `HealthCmd=` with `Notify=healthy`, so an app that starts but does not work
  also counts as failed. This covers `podman auto-update` only. A major version
  switch or an edit that fails its health check raises an alert and stays as is.
  Three things to handle, all seen in phase 0:
  - The container is down until its start times out (`TimeoutStartSec=`, 90 s by
    default), because podman doesn't give up when a check fails. An app that ignores the
    stop signal adds up to 90 s more. Suggest a shorter time that suits the app.
  - The tag still points at the bad image, so every later run tries it again, with the
    same downtime. Show this on the Updates page and offer to pause updates for it.
  - `podman-auto-update.service` succeeds even when it rolled something back. Alerts must
    come from the container's own unit, and the last results from the service's log.
- Show the version actually running, from the image's labels or by matching its
  digest. Say "unknown" rather than guess. Labels are handed down from the image an
  image is built on, so one counts only if it fits the tag.
- Images with no series tag stay pinned and get manual suggestions. `latest` gets
  a warning that major versions arrive unattended.
- Each tag check runs on a machine that uses the image, since that is where the
  registry login is. Results are kept in memory only.
- In a git folder, Switch is a commit. v1 refused it.

### 5.4 Interface

The design, style and build order are in [v2-frontend.md](v2-frontend.md), which is
still subject to change. In short:

- **Six sections** in a top bar: Overview, Apps, Resources, Updates, Machines,
  Settings.
- **Apps:** one list for all machines, grouped by folder, pod or machine; a folder is
  an app. A side panel opens a unit without losing the list.
- **Resources:** volumes, networks, images, ports, secrets, variables and registries
  for all machines, each with what uses it.
- **Machines:** connection, versions, health, git syncs, timers and defaults.
- **Ctrl+K** jumps to any unit, resource, machine or action.
- Works on a phone, in light and dark, by keyboard and with a screen reader. Status
  is never shown by colour alone.

CPU and memory come from systemd's own accounting. Fetch them only for visible
rows, and only while the page is open.

### 5.5 More from systemd

- **Alerts without sooth:** a `sooth-alert@.service` that posts to a webhook or
  ntfy, connected through `OnFailure=` in a drop-in for each kind, such as
  `container.d/50-sooth-alert.conf`. It runs a small script, which needs only `curl`.
  With `Restart=`, some versions of systemd (255, for one) start it at every failure and
  not only at the last. So the script goes on running until the service has been up
  for ten minutes, because systemd doesn't start it a second time meanwhile. It says
  nothing if someone stopped the service.
- **Machine defaults:** edit `container.d/` drop-ins as "applies to every
  container on this machine".
- **sooth's own tokens:** `systemd-creds` user credentials.
- **Timers:** list each machine's timers with last and next run. `systemctl
  list-timers` works out the dates: "5 minutes after the last run" is planned by a clock
  that stops while the machine sleeps, and only there can that be turned into a date.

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
- Components from Bits UI, styled with Tailwind using the tokens in
  [v2-frontend.md](v2-frontend.md).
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
long-lived branch, `v2-small`, started from `main`. `main` keeps taking v1 fixes,
merged into `v2-small` regularly, until phase 7.

### Phase 0: prove the risky parts

Throwaway code, run on a Debian 13.8 server with Podman 5.4.2 and systemd 257.13, about
230 ms away.

- [x] SSH and D-Bus to a real Debian 13 machine: status, start, signals, a
      dropped connection, a reboot.
      **Works.** One call is one round trip. Connecting takes about 3 s at this distance,
      1 s over a shared connection. A killed connection is noticed at once and a silent
      one after 15 s (`ServerAliveInterval=5`, `ServerAliveCountMax=2`). Retrying every
      2 s got it back by itself 16 s after the server booted. The reboots took from 1 to
      over 2 minutes, so never stop retrying.
- [ ] `sooth-sync` in a rootless container reaching the user bus with `keep-id`,
      with and without SELinux.
      **Works without SELinux**, and is refused without `keep-id`, as expected. Files it
      writes belong to the user, and `ssh` takes a key from a podman secret as it is. Still to do on a machine that enforces SELinux.
- [x] `sooth-sync` running the machine's generator and `podman pull` through
      `StartTransientUnit`, and reading their result.
      **Works**, including failures and timeouts. The generator is
      `/usr/lib/systemd/user-generators/podman-user-generator -dryrun -user` with
      `QUADLET_UNIT_DIRS`. One bad file makes it exit 1 and name that file, while it still
      prints the good ones, except when a line can't be read at all: then every quadlet
      in that folder is missing (section 4.4).
- [x] A symlinked quadlet folder on Podman 5.4: loading, reboot, relative paths.
      **Works**, with drop-ins and subfolders. Relative paths start from the real folder.
- [x] `ExposeHostPort=` on pod members and `Network=host` containers starts
      cleanly.
      **Works** for both, and the published pod port still answers.
- [x] `podman auto-update` with a series tag, `Notify=healthy` and a broken image
      rolls back.
      **Works**, with and without `Restart=on-failure`. Without `Notify=healthy` the broken
      image stays. Section 5.3 lists three side effects.

**Done when** all six have an answer. Only the SELinux half of the second is open. If it
fails, change section 5.2 before phase 5; nothing earlier depends on it.

### Phase 1: foundations

- [x] Workspace, crates, CI, generated types, size limits.
- [x] `quadlet`: the lossless type; port naming, references, ports, version tags
      and their tests.
      Reading was checked against podman's generator, which differs from v1 in several
      ways; `AGENTS.md` lists them. Not ported: v1's pod tree helpers, which the new Apps
      list doesn't need.
- [x] `host`: both transports, systemd, files, podman, journal. Image update checks
      follow with their page.
- [x] Live model, event stream, login, API errors.
      **Done**, tried with this machine and the phase 0 server, including a connection
      that is cut and a server that reboots with the app open.
- [x] Svelte shell: navigation, theme, connection state.
      **Done**, with login, a plain Apps list and a first Overview: 31 KB of JavaScript.
      Resources, Updates and Machines only say that they aren't built yet. The checks in a
      real browser (axe, screenshots, no outside requests) are still to come.

**Done when** the app lists units from one local and one SSH machine, live, and
survives the SSH machine rebooting. **Done.**

### Phase 2: daily use

- [x] Apps list: grouping, filters, selection, bulk actions, CPU and memory.
- [x] Unit page with the edit lock, diff, conflicts and editor help.
- [x] The write path from section 4.4, including the staged check.
- [x] Create, delete, move, folders, env files, drop-ins, live logs. A folder is made by
      using it.
- [x] Ctrl+K, keyboard use, phone layout.

**Done when** you can manage your own machines with it instead of v1, without git
or updates.

### Phase 3: machines and host pages

- [x] Add, test and remove machines; host key confirmation; clear help when
      linger, podman or SSH is missing. **Done**, tried with a real SSH server on the
      machine sooth runs on: a new key, a refused login, a changed key, another key than
      the one that was compared. Turning on lingering has only been seen to fail there,
      without logind. A machine can't be renamed: remove it and add it again.
- [x] Secrets, registries and environment per machine. **Done**, as the first three kinds
      in Resources, tried on this machine and over SSH, with a small registry that asks for
      a password. What a quadlet needs and its machine doesn't have is marked in Apps,
      Overview and Resources. A secret or variable that is used can't be removed.
- [x] Ports with conflicts: in Resources, with who answers in a pod, and a mark in Apps
      and Overview where two quadlets want the same one. Two different addresses don't
      clash. Tried on this machine and over SSH, with an image that comes and goes.
- [x] Machine defaults: a tab on each machine, for the drop-ins that are about all of a
      kind. Podman adds them after the quadlet, so they win over it. The page says so,
      and who has another file in their place. Tried on this machine and over SSH.
- [x] Alerts: a tab on each machine, to ntfy or a webhook, with a test. The machine sends
      them itself. Tried with a real ntfy server while sooth was stopped, with a container
      that can't start, one that fails over and over, and one that systemd gives up on.
- [x] Timers: a tab on each machine, with the last and next run of each, how the last one
      went, and a link to the quadlet it starts. Only to look at. Tried with a real systemd,
      locally and over SSH.

**Done when** v1's host pages work for every machine.

### Phase 4: updates

- [x] Series suggestions, auto-update timer control, pending and last results: on the
      Updates page, for each machine and container. Tried with real podman and a registry
      of its own: following a series, an update that worked, and one that podman took back.
- [x] Major versions to decide on, Switch, running version, health check hint. Tried with
      real podman, locally and over SSH at once: a switch that worked, one of an `.image`,
      one that didn't start, and one of a file that had changed meanwhile.
- [x] Volume backup and restore, with a backup folder per machine: for each volume in
      Resources, before a switch, and a tab on each machine. Tried with real podman, locally
      and over SSH: an app whose new version changed its data and didn't start, brought back
      with the old tag and the backup; a lost connection while copying; a file that isn't
      whole; no room; and rootless, where the files keep their owners.

**Done when** a patch update arrives with sooth stopped, and a major switch works
across two machines.

### Phase 5: git

- [x] `sooth-sync` binary, image and publishing. A push to `v2-small` publishes the image as
      `edge`; `2` comes with the release.
- [x] The sync steps in section 5.2, including the gaps closed from v1.
      Tried in its container with real podman and a repository over SSH: changed, new and
      removed containers, env files and mounted folders, a commit podman rejects, no network,
      an image that doesn't exist, one that doesn't start, and a sync stopped half way.
- [x] Setting it up in sooth: quadlet, timer, key, state and "Sync now" for each machine.
- [x] Edit, commit, push, apply; conflicts; changes made on a machine; history.
      Tried with real podman and a repository over SSH, logging in with a key made by sooth.
- [x] One repository serving several machines: after a push, sync all that use the file.
      Tried with two systemds that have their own podman, one over each of two SSH servers:
      an edit through links, a folder without a timer, a machine that is offline, a commit that
      podman rejects, and a new version for both, also when one of them couldn't be prepared.

**Done when** an edit in sooth reaches two machines through git, a push from
elsewhere arrives with sooth stopped, and a broken quadlet pushed from elsewhere
leaves the running containers alone, alerts once and isn't tried again until the
next commit.

### Before phase 6: what was left of the interface

- [x] Activity on Overview, why something failed, memory of each container, and what there
      is to update.
- [x] Settings: password, how often registries are asked, who commits are from, and how sooth
      is set up.
- [x] The generated service, starting at boot, and updating chosen containers now.
      Tried with real systemd and podman, locally and over SSH.
- [ ] Sooth updating itself. It needs v2 releases, so it comes with phase 7.

### Phase 6: upgrade guide

- [x] Write `docs/upgrading-to-v2.md` for users. Start it in phase 1 and add each
      change as it lands, so nothing is reconstructed from memory at the end.
      Every entry gives what changed, who it affects, and the exact steps with a
      before and after:
  - Requirements: Podman 5.4, systemd 257. Check these before upgrading.
  - Pod ports and host-network ports: from `.sooth/port-notes.toml` to
    `ExposeHostPort=` in the quadlet, or in the repository for git folders.
  - Git syncs: from `[[git_syncs]]` to a sync set up in v2, including deploy keys
    and what to do with the old checkout and any uncommitted edits in it.
  - `github_token`: no longer read. Set up sooth's login for each repository instead.
  - Pinned tags: moving to series tags and turning on the update timer.
  - Pages that moved or went away, and where each task is done now.
  - `config.toml`: which settings carry over and which are ignored.
  - Going back to v1.
- [x] v2 starts with a v1 `config.toml` and keeps the login. If it finds v1 port
      notes or git syncs it leaves them alone, says that they are no longer used,
      and links to the guide.
- [x] `install.sh` is also how v1 users update. When it finds v1, it says that v2
      is a major change, links to the guide, and asks before going on. Without a
      terminal it stops, unless a flag allows it.
- [ ] Protect v1 installs before **any** v2 release, betas included. v1 installs
      the newest release of any major version and does not see GitHub's
      prerelease flag, so `Auto` mode would take a beta. It accepts any file
      whose name contains the target triple, or both the architecture and
      `linux`. Name v2's files `sooth2-amd64` and `sooth2-arm64`, which match
      neither, and test that against v1's updater. Also ship a 1.x that stays on
      1.x and links to the guide.
      Built: the names, the test (`crates/server/tests/release.rs`) and the change for 1.x.
      **That 1.x has to be released before the first v2 beta.** Until it's installed, v1
      only shows an error once there is a v2 release, and finds no newer 1.x either.

**Done when** someone who hasn't seen the code can upgrade a real v1 setup, with a
pod, host ports and a git sync, using only the guide. Tried with v1.1.1 as released, in a
container with podman 4.9: there, back, and with an uncommitted edit and files that aren't in
git. Someone who hasn't seen the code still has to try it.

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
| `quadlet/portnotes` | Drop; v2 only notices the file and links to the guide |
| `web/*`, `frontend/*` | Replace |

Leaves the interface: drag-and-drop filing (use Move or a bulk move), the pod
picker page (use **New**), and the separate Volumes, Networks, Images, Ports,
Secrets, Environment and Registries pages (now one Resources section).

## 10. Risks

| Risk | Response |
|---|---|
| The rewrite stalls halfway | Phase 2 must be good enough for daily use; everything after it adds to a working tool |
| One login now controls every machine | Local-only by default as today, a clear warning when exposed without TLS, SSH keys never leave `~/.ssh`, limit login attempts |
| The sync container can control all user services through the bus | Same power v1 already has. Publish signed images, pin the major version, document it |
| Automatic updates break an app | Health checks with rollback, volume backup, and per-unit opt-out |
| Slow or sleeping machines | Every call has a timeout; one machine never delays another |
| Upgraders lose port notes or syncs without noticing | v2 reports leftovers from v1 and links to the guide (phase 6) |
| v1 machines install v2 by themselves | Different download names from the first beta on (phase 6) |
| Podman and systemd differ between machines | Detect versions on connect and hide what isn't supported |
