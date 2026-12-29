# AGENTS.md

Working notes for AI coding agents in this repo. Keep this file in sync when
the architecture or conventions below change.

## What this is

`sooth` is a rootless Podman Quadlet dashboard: an Axum web server that reads
`~/.config/containers/systemd/*.{container,volume,network,pod,kube,build,image}`
and drives the units they generate through systemd's **user** D-Bus manager.
There is **no database and no cache** (one exception: `imagetags` keeps
registry tag listings in memory) — the quadlet directory on disk and
systemd's own state are the single source of truth, re-derived on every
request. See `README.md` for the user-facing description.

Rust 2024 edition, stable toolchain. HTML is server-rendered with `maud`;
interactivity is htmx + SSE plus a small bundled JS layer.

## v2, in `crates/` and `web/`

v2 is a rewrite that follows `docs/v2-plan.md` and `docs/v2-frontend.md`. It
grows in `crates/`, beside v1 in `src/`, on the `v2-small` branch. v1 stays
untouched there, so fixes from `main` merge cleanly, until v2 replaces it.
**Everything below this section describes v1.**

| Crate | State | Contains |
|---|---|---|
| `crates/quadlet` | Done for phase 1 | Reading and editing quadlet files. No I/O, no async |
| `crates/host` | Done for phase 1 | One machine: transport, systemd, podman, files, journal, secrets, registry logins, variables, volumes and their backups, podman's own updates, which folders come from git, the live model |
| `crates/sync` | Done | Bringing a folder up to date from git and applying it, and setting that up on a machine (`setup`). Builds `sooth-sync`, which runs in a container of its own (`Containerfile`), without sooth |
| `crates/server` | Config, login, what v1 has left behind, errors, event stream, adding and removing machines, a unit's text and generated service, activity, sooth's settings, updating chosen containers, editing, env files, drop-ins, machine defaults, timers, alerts, image updates, backups, git syncs, commits, folders, secrets, registry logins, variables, logs and actions, serving `web/` | HTTP API, login, config, embedded UI. Builds `sooth2`, which becomes `sooth` once v1 is gone |
| `web/` | Login, top bar, Apps list with filters, groups, bulk actions, CPU and memory, folder menus, and a side panel with start, stop, restart, edit with suggestions, env files, drop-ins, new, move and delete, Ctrl+K, History, Machines with their git syncs and local edits, defaults, backups, timers and alerts, Resources with volumes, ports, secrets, variables and registries, Updates, Overview with activity, Settings | The interface: Svelte 5, TypeScript, Tailwind, Vite |

A crate may only depend on those above it. Lints are in the root `Cargo.toml`
(`unwrap`/`expect` are denied outside tests).

`crates/quadlet`:

- `QuadletFile` (`file.rs`) keeps every byte. Parsing never fails: lines podman
  can't read are kept and listed by `problems()`, and edits are refused until
  they're fixed. All edits go through `set`/`add`/`replace`/`remove*`; a value
  that wouldn't read back the same is refused.
- **Its reading rules are podman's, not systemd's or v1's**: case-sensitive
  names, last duplicate wins, an empty value resets, repeated sections merge,
  and `\` joins lines with nothing in between and carries on past blank lines.
  Change one only if podman does, and extend `tests/podman.rs`.
- `Unit::service()` honours `ServiceName=`. Never work a service name out from
  the file name alone.
- `refs` covers `Mount=`, `.kube` and `.build` too, so "used by nothing" can be
  trusted when offering to delete.
- `refs::variables` are those podman or systemd fill in from the machine; `needed_variables`
  leaves out what a service may get in another way, and only that may be called missing.
- `version` reads tags. `series` are those to follow instead of an exact one, `upgrades` the later versions
  a tag doesn't bring. What a tag means depends on which others there are, so both want all of them.
- `ports::by_unit` says who can be reached where, who answers in a pod and who else wants the
  port. What the files don't say comes in as `Known`. A value it can't read or fill in is left out.
- `dropins` says which drop-ins apply and in which order, which of them are about many (`common`), `env` what podman makes of an env
  file. Both follow podman, not systemd: an env file's values are literal, quotes included.
- `tests/properties.rs` checks any file round-trips and an edit changes only its
  line. `just test-podman` compares the crate with the installed podman.

`crates/host`:

- `Transport` (`transport.rs`) is the only code that knows whether a machine is
  local or behind SSH. Everything else goes through `run`, `output`, `stream`
  and `bus`, so never use `std::fs` or `Command` for something on a machine.
- `Transport::Outside` (`outside.rs`) is for a program in a container: systemd runs the script on the
  machine, as a service that exists only for this. It can't `stream`. Its folder has the same path inside
  and outside.
- A `Cmd` is a POSIX `sh` script sent to `sh -s` over stdin. Changing values go
  in with `arg()` and are used as `"$1"`; never format them into the script. To
  give a program a secret: `printf %s "$1" | program`.
- `files` reads the whole folder in one round trip and writes only if the file
  still has the text the edit was based on (`Revision`). `check` runs podman's
  generator on a copy, before and after a change, and reports only what's new,
  including services that would disappear. `Check::compare` decides what counts as a change to a
  service. The generator doesn't write everything in the same order each time, so never compare its
  text as it is.
- `find` in `files.rs` leaves out `.git` and v1's `.sooth`, so neither shows up as part of the quadlets.
- `LiveUnit::unit` is the quadlet's own file, for showing and editing. `whole` is what podman
  goes by, with the drop-ins added: use that for everything the unit *does*.
- Env files aren't in the snapshot, because they can hold passwords. `Files::env_files` reads
  them when asked for. Nothing notices when one changes; saving compares the text.
- `move_to` and `remove` take a list of files to go `along`. Nothing is moved if something is
  in the way of any of them.
- `LiveUnit.ports` is worked out from all files of a machine, because a pod's ports are
  also those of its members, and from `Reading`: the variables, and the `EXPOSE` of the images
  in `images_to_ask`. `LiveUnit.image` can be in another file too, an `.image`. So `set_tree` and
  `supply` both call `relate`.
- `Systemd::usage` asks for three properties of each unit, so ask only for units someone
  sees. It isn't in the snapshot: it changes all the time. Without cgroup v2 systemd
  doesn't count CPU time, unless told to, and `cpu` is `None`.
- `supplies` reads the names of secrets, the registry logins and the variables, all at once. A
  secret's value is read only by `secret_value`, and is in no snapshot, argument or log.
- `environment` writes only `environment.d/50-sooth.conf`, the same file as v1. A value that was
  set over D-Bus, as v1 does, wins over the file, so `set_variable` unsets it before it reloads.
  Systemd takes an empty value for none.
- Podman keeps a login only until the next restart. `log_in` writes it to `~/.config/containers/auth.json`,
  which podman reads too, and takes the other one away, because that would win.
- `alerts.rs` has a machine tell someone about failures, without sooth: a drop-in for each kind starts
  `sooth-alert@.service`, which runs `alert.sh`. That stays running until the service has been up for a
  while, because systemd starts it at every failure: that's how there is one message for each. What it
  finds out is asked of systemd, never of podman. After a change to any of these files, machines say
  "Incomplete" until alerts are set up again. The address and the token are secrets: they stay in
  `alert.conf` (mode 600), go to `curl` over stdin, and are never sent to the browser.
- `backups.rs` runs `backup.sh` as a service of the machine's systemd, so that it's finished, and the
  containers start again, without sooth. The service's name is also what keeps a second one from running.
  Whatever can be checked is checked before anything is stopped. After the volume was emptied a failure
  leaves the containers stopped (exit code 3). The files are the only list there is. A copy has a name that
  isn't a backup's until it's whole. The usual folder is made when needed, a chosen one never is.
- `volume_size` reads every file of a volume, so ask only for one that someone looks at.
- `timers.rs` reads timers when asked, because their dates change with every run. The dates come from
  `systemctl list-timers`, never from D-Bus: there some of them are of a clock that only the machine has.
- `activity.rs` makes events of systemd's messages in the journal, which it finds by their ids, never by
  their words. A stop and a start soon after are a restart, and repeated failures are one event.
- `journal::last_words` goes by the order of the lines: what a short-lived process says can lack the run's id.
- `Files::loaded` has the service as systemd has it, or podman's reason why there is none.
- `updates.rs` is about podman's own updates. What a run did is read from its log, because the service
  succeeds even if podman went back to an old image. `waiting_updates` and `tags` ask registries,
  which can take minutes and has limits.
- `syncs.rs` knows which folders come from git: those that a container with `SYNC_REMOTE` and `SYNC_FOLDER`
  names. Everything that changes a quadlet or a drop-in asks `not_synced` first, or the next sync would stop
  at the edit. Env files are let through. A key is made on the machine, and only its public half is read.
- `keep_supplied` in `machine.rs` reads the supplies beside the rest, because podman can be slow. If
  podman fails, `Supplies::problem` says so and the connection stays.
- `Systemd::act` waits for the job, and after a start for one more second, before
  it reads the state: a job that is `done` says nothing about the container still
  running. `Outcome::problem` says what's wrong. An action that another one
  replaced, as when a slow start is stopped, isn't a problem.
- `Machine` (`machine.rs`) is a machine's one task, and the only thing that
  writes its `Snapshot` (`model.rs`). It reads everything on connecting, then
  follows systemd's signals and looks for changed files. Any failure ends the
  session; connecting again reads everything anew. Don't patch the snapshot
  after an action: systemd's signal does that.
- `Machine::save`, `move_to` and `remove` change a file, reload systemd and wait until the
  snapshot shows it, so that whoever reads next doesn't get the old state.
- `Machine::remove` stops the service while its file is still there: without it systemd
  doesn't know podman's stop commands. If it doesn't stop, the file stays.
- If a quadlet is a link, moving and removing are about the link, but writing goes
  through it.
- `Follower::next` compares the last snapshot it returned with the current one,
  so nobody can miss a change. A new field in `Snapshot` needs one in `Update`,
  `is_empty` and `changes_since`, or a change to it is never sent.
- `Retry::after` decides when to connect again by itself. Not at all if only a
  person can solve it (a missing program, an unknown or changed key): that waits
  for `Machine::retry`. A refused login is retried at most every minute, and
  following the machine doesn't hurry it, or the user could be locked out of
  their server. What `HELP` in `web/src/status.ts` promises has to match.
- `host_key.rs` is for a machine's key, and always goes through `ssh`, never `ssh-keyscan`,
  which ignores `~/.ssh/config`. It adds only a key whose fingerprint someone has compared,
  and never replaces one.
- `Machine::stop` works on a shared machine: whoever still has it finds it offline. Nothing
  tells us when podman is installed or lingering changes, so `Machine::retry` reads the facts again
  if it's connected.
- `machine/tests.rs` runs the task against a fake machine on a paused clock.
- `FolderWatch` (inotify, this machine only) is just a hint to look sooner. The
  regular look at `Files::stamp` is what can be relied on.
- `Systemd::changes` always drains its signals: unread ones would block every
  other reply on that connection.
- `just test-machine [host]` runs the tests on this machine or over SSH. Run
  both after a change here; CI runs neither. Never write a real host name into
  the repo. All tests in `tests/machine.rs` share one SSH connection: what ends it, as
  `Machine::stop` does, belongs in `tests/connection.rs`. A server allows about 10 sessions on a
  connection; `ssh` opens another one for more, so not too many tests may run at once.

`crates/sync`:

- `Sync::run` (`sync.rs`) does one round, a timer the next. The steps and the reasons are in section 5.2 of
  `docs/v2-plan.md`. It keeps nothing but what is in its state folder: `repo`, `known_hosts`,
  `failures.json`, `unfinished.json` while it changes something, and `discard.json` if someone discards local edits.
- Until `carry_out` nothing that runs is touched, so what fails before may be tried again every time.
  A failure after that is final for its commit (`Failure::is_final`), or services would stop and start every
  few minutes.
- `unfinished.json` is written before the first change. The next run carries it out again, so every step of
  `change` has to be fine with having been done already.
- Sooth reads `failures.json` and `state.json` (`record.rs`), also those of older versions: a new field has to be
  optional. It exits with an error only for a failure that isn't in there, because
  that is what alerts someone.
- What it does to a service is decided in `plan.rs` from what podman makes of the files, never from the names of
  changed files alone.
- `Machine` is all it asks of a machine. Tests use the made-up one in `testing.rs`, with a real git repository.
- Nothing that's in the checkout but not in the repository is ever overwritten or removed: containers keep data there.
- `setup.rs` and `mirror.rs` are all that sooth uses. `setup.rs` adds, changes, runs and removes syncs. The quadlet and the timer are
  the only list. `change` touches only the lines that it's about, because people edit them. The secret is a key or
  a token by the address alone.
- `run_anew` waits for a sync that is running and then starts another one: systemd ignores a start while it runs, and
  that one may have fetched too early.
- `mirror.rs` is a bare clone to commit from. A commit is made from the changed files alone. Never merge lines and
  never force a push. A token goes to git through a helper that reads its file, so it's in no argument.
  `uses` says whether a folder has a file, also behind a link. `setup::repository` says whether two addresses are one repository.
- `ssh` gets a copy of the key that nobody else can read (`git::only_ours`), or it refuses it.
- `tests/machine.rs` does all of it on a machine, with a repository made there: part of `just test-machine`. It
  downloads the published image; `SOOTH_SYNC_IMAGE` takes another one, such as from `just sync-image`.
- `just sync-image` builds the container. `sync-image.yml` builds it for pull requests, and publishes it.

`crates/server`:

- `cargo run -p server` starts it, with the same `config.toml` and `SOOTH_`
  variables as v1. Use `SOOTH_CONFIG` and another `bind_addr` to try things.
- Requests read the live models (`Machines`) and never wait for a machine. The
  exceptions are a unit's log, which is only on the machine, `usage`, `timers`, `syncs`, `alerts`, `backups`, `updates`, `retry`, `/api/ssh`, and actions.
- `Machines` can change while it runs. Never keep a list of machines: take
  `find` or `list` each time. After a change the event stream begins again with a snapshot.
- `config_file.rs` is the only thing that writes `config.toml`: `[[machines]]`, `backup_dir`, and what `settings.rs`
  can change (`Machines::configure`, which refuses what a variable would undo at the next start). It
  changes the text, so comments and v1's keys stay where they are. If `SOOTH_MACHINES`
  is set nothing can be changed, because that wins at the next start.
- `ssh.rs` is about machines that sooth doesn't have yet. It never closes a connection it
  has opened: another machine may share it.
- `api.rs` has the routes. A new one goes into `for_users`; anything outside it
  is open to everyone. Requests that change something need the header
  `x-sooth-csrf`, which `only_own_pages` checks for all routes.
- A stream outlives the check that let it in, so it has to end with
  `Session::over` and `App::shutdown`. Send every stream with `events::respond`,
  which sees to that.
- A browser can't read why a stream was refused. So `units::logs` says it in the
  stream, as `LogEvent::Failed`, and nothing may follow that.
- `units::act` runs the action in a task of its own, so that it's finished even if
  the browser goes away. It answers after 45 s at the latest, because proxies and
  browsers give up; the event stream shows the rest.
- `units::act_on_all` answers with a stream, eight at once on each machine. It goes on if
  the browser leaves, too.
- `units::save` writes what podman rejects, because that costs only this one unit and
  the review says so. It refuses what podman can't read: that would take every quadlet
  in the folder down. It never restarts anything.
- `supplies.rs` answers from the snapshot what is used and what is there already, and refuses to
  remove what is used. Values and names come in the body, never in an address.
- `repos.rs` commits and pushes, one at a time for each repository, and only if a file still is what somebody has looked
  at. Then `bring` has the machine sync, in the background, and all `others` that have the file, each a `Target`. Those
  without a timer only wait (`Way::Waits`). `commits.rs` has the routes. Never write into a synced
  folder instead: a change without a `message` is refused there, and only an env file that isn't in the repository
  goes to the machine.
- The clones are in `~/.cache/sooth/git`, sooth's logins in `git/` beside `config.toml`. Neither goes to the browser,
  except the public half of a key.
- `syncs.rs` hands on to `sync::setup`. What went wrong in a sync isn't an error of `run`, but in what is read
  afterwards. Only one that couldn't begin is.
- `switch.rs` gives containers another tag. It downloads the image before it writes anything, and
  writes only what `updates::suggestion` gives, if the file still has the text that was looked at.
  If it's asked to, it backs up volumes after the download, and doesn't switch if that fails. A commit reaches every
  machine that has the file, so nothing is committed before all of them are prepared (`Together`).
- `backups.rs` has one turn for each machine (`Place`), so a second backup waits. It answers with a stream,
  and goes on if the browser leaves.
- `v1.rs` says what v1 did that v2 doesn't: its git syncs, from `config.toml`, and its port notes. It leaves out
  what is set up in v2 by now, and never changes either.
- `sooth2 --version` prints `sooth 2…`. `install.sh` looks for that text in a binary to know which major version it is,
  so keep it.
- `tests/release.rs` checks that v1's updater takes no file of a v2 release (`sooth2-amd64`, `sooth2-arm64`), with the
  names from `release.yml`. `install.sh` asks before it goes from 1 to 2; `scripts/test-install.sh` runs it with
  made-up releases, and CI runs both.
- `settings.rs` has in `Current` what sooth goes by now. A setting that is only read at the start is shown, not changed.
- `looks.rs` is what is asked of a machine about one unit that someone looks at. `renew.rs` downloads the newest
  build for the same tag, and restarts only what runs an older one. `activity.rs` puts the journal, podman's last
  update run and the syncs together. None of it is kept.
- `images.rs` reads an image's labels. Anyone can write anything there, so a link is put together only
  from the parts that are known, and a version counts only if it fits the tag.
- `updates.rs` keeps what registries say in memory, for each machine, and asks for it in the background.
  It looks again after some hours, after a run of podman's, or when other containers are to be updated.
- `units::answers` only suggests a text. Whoever changes a quadlet for the user, without them
  typing it, does it this way: `edit.suggest` in `web/` opens it as a review.
- `beside::own` decides which files are only about one quadlet, and so move and go with it.
  In doubt a file isn't its own. `beside` writes only drop-ins and env files that a container
  names: anything else in the folder may be config or data.
- `beside::defaults` are the drop-ins that are about many quadlets. New ones go only into
  `container.d` and the like at the top of the quadlet folder.
- All changes to files go through `units::change`, which finishes them even if the browser
  goes away. Names for new files and folders are checked by `new_unit` and `folder_for`.
- `types.rs` is all JSON that goes in or out. After a change run `just types`;
  a test fails while `web/src/api/types.ts` is out of date. A quadlet's text
  isn't in the event stream, because it can hold passwords.
- An error is an `ApiError` with an `ErrorCode`. The code decides the status.
- `web.rs` serves `web/dist` for every address that isn't under `/api`. It's
  inside release builds; debug builds read it from disk. It may be missing, so
  Rust builds without Node, and tests must pass either way.
- Its content policy allows nothing inline: no inline scripts, and no `style`
  attributes in HTML.

`web/` (it has its own `package.json`; the one at the top is v1's):

- `just dev2` builds everything and starts v2, with its settings in `dev.toml`
  (not in git: it can name real hosts).
- `just mock [scenario]` shows it with made-up machines from `mock/data.ts` and repositories from `mock/git.ts`:
  `full`, `trouble`, `empty`, `connecting` or `many`. No server, podman or
  password. A new route or field needs its answer in `mock/server.ts`, and a new
  state on screen its example in `mock/data.ts`. It doesn't replace trying things
  with `just dev2`: nothing in it is real, and it has no content policy.
- `just web` builds it, `just web-check` runs what CI does. While working on it,
  run `cargo run -p server` and `npm run dev` in `web/`; `SOOTH_URL` says where
  the server is if not on port 8420.
- `state/machines.svelte.ts` is the copy of the server's model, and only the
  event stream writes to it. After an action, wait for the stream; don't change
  the page yourself. Machines are replaced, never changed in place.
- `state/actions.svelte.ts` only knows what was asked for and isn't over yet, and
  why the last action on a unit failed. `allowed` in `status.ts` decides what can be
  asked of a unit.
- `health` in `status.ts` says what a machine lacks. Machines and Overview both show it.
- `HELP` there is also shown for a machine that is only being added, so what sooth does by itself goes
  into `retries`.
- `resources.ts` says what the kinds in Resources are, who uses each thing and what is missing. The
  page, Apps, Overview, Ctrl+K and the editor all go by it. A new kind goes into `RESOURCES`: `pages/resources/`
  shows its columns by itself, and has its details in `Details.svelte`. The page is loaded with `import()`.
- `updates.ts` decides which group on the Updates page a container is in, and what still counts of
  podman's last run. `pages/updates/review.ts` opens a change of the tag or of `AutoUpdate=` as a review. `decisions` groups what could be switched to a
  later version; `state/switching.svelte.ts` does that and knows how far it is, also while other pages are open.
- `renew.ts` says which containers have something to download, for the Updates page too. `state/renewing.svelte.ts`
  does it, also while other pages are open.
- `state/looks.svelte.ts` asks why a unit failed and whether it starts at boot, again whenever the unit changes.
  `FailedNotice` shows it, in the panel and on Overview.
- `pages/overview/FromV1.svelte` shows what v1 has left. It links to `docs/upgrading-to-v2.md`, whose headings "Git syncs" and
  "Ports" are part of these links. When a page or button named in that guide changes, change the guide too.
- `pages/overview/activity.ts` puts what happened into words. What Overview has to ask for is in `More.svelte`, not in the first load.
- `backups.ts` puts backups into words, and says who is stopped for one. `state/backups.svelte.ts` does them
  (`jobs`, also while other pages are open) and knows which there are (`Copies`, for as long as a page shows them).
  `pages/backups/` is what Resources and Machines share.
- `syncs.ts` says which folders come from git; whatever offers to change a file asks `syncedFolder`, and then asks for a message. The words for syncs are in
  `pages/machines/syncs.ts`, not in the first load. `state/syncs.svelte.ts` reads how they went from the machine, again
  whenever a sync has started or ended (`newsOf`). A sync isn't one of `apps`, so it isn't counted, and its status is
  `unitStatus`, not `statusOf`.
- `state/commits.svelte.ts` follows each commit until all its machines have it, also while other pages are open. `CommitNotice`
  shows that, and `SharedHint` says beforehand who changes too. The words are in `pages/apps/shared.ts`. In a synced folder `edit.git` is set: `edit.look()` asks the repository when a file is unlocked, and
  `edit.ahead` says that it has another version than the machine.
- `pages/apps/panels.ts` loads the side panel and New with `import()`. Import them only from there, or they are in the
  first load again.
- `state/usage.svelte.ts` asks for CPU and memory of what is on screen: attach
  `usage.watch(unit)` to the element that shows them.
- `pages/apps/filters.svelte.ts` has what the list shows, read from the address. Links
  within Apps come from it (`filters.unit`, `filters.list`), or the filters are lost.
  `groups.ts` applies them, without Svelte. Actions on several units apply only to rows
  that are ticked **and** listed.
- `state/edit.svelte.ts` is the one unlocked file. It's the `router.guard`, so all
  navigation has to go through `router`, or unsaved text is lost. `beside` says if it's an
  env file or a drop-in; `finish` in `pages/apps/saving.ts` saves and locks any of them. It compares hashes to
  notice that the file has changed; `rebase` is the only way to go on after that. A new
  file is one too, with `isNew`.
- `defaults.ts` says who gets a machine's defaults. They belong to no quadlet, so `edit` has them
  with `beginDefault` and `createDefault`, on the machine's page. `RestartNotice` is for any
  change that several units get only with a restart.
- `timers.ts` puts schedules into words, but only those it knows for sure. Any other stays as systemd writes it.
- `AlertsTab` reads from the machine, because nothing about alerts is in the model. While it changes
  something it doesn't read, or it would show half of it. `ALERT` in `defaults.ts` is the name of
  the drop-ins, as in `crates/host/src/alerts.rs`: change both.
- `ui/Dialog.svelte` is the browser's own `<dialog>`. Render it only while it's open.
- `ui/Menu.svelte` is a ⋯ button with a list. An item that can't be chosen now says `why`.
- `ui/Combobox.svelte` is a text field with a list to choose from, for when something new can
  be typed too. Its list is a popover, or a dialog would cut it off.
- `editor/` holds CodeMirror and is loaded with `import()` on the first Edit. Import
  only types from it elsewhere. It lives in a shadow root, because the content policy
  forbids the `<style>` element it would add to the page, so Tailwind's classes don't
  work in there. The mock has no policy: try changes to it with `just dev2`.
- `editor/suggest.ts` decides what is offered while typing, without CodeMirror, and
  `complete.ts` shows it. What they know about keys is in `editor/keys.json`, which `just
  keys` makes from podman's sources and manual, for each version from 5.4 on. Never edit it
  by hand. `TAKES` says which keys take a quadlet, like `crates/quadlet/src/refs.rs`: change both.
- `jump/find.ts` decides what Ctrl+K finds and in which order. A new page goes into
  `pages.ts`, which the top bar and Ctrl+K share.
- A `<dialog>` is opened with `{@attach modal}`, which also puts the focus back. When what
  has the focus goes away for another reason, send it somewhere: at best to `[data-title]`,
  with `ui/focus.ts`.
- On a touch screen nothing that is typed in may be smaller than 16 px, or an iPhone zooms in.
- `api/`, `status.ts`, `backups.ts`, `resources.ts`, `defaults.ts`, `timers.ts`, `highlight.ts`, `editor/suggest.ts`, `jump/find.ts`, `diff.ts`, `templates.ts`, `usage.ts`, `updates.ts`, `renew.ts`, `pages/overview/activity.ts` and `log.ts` know nothing about Svelte, so
  they can be tested in Node.
- What is open is in the address, and only there: `router.unit` and `router.query`.
  Build a unit's address with `unitHref`.
- The event stream replaces a unit when its file changes, even if nothing in it
  looks different. That is how the Quadlet tab knows to read the text again.
- `highlight.ts` follows the reading rules of `crates/quadlet`. Change both.
- Apps is as high as the window, and its list and panel scroll by themselves. The
  other pages, and all pages on a phone, scroll as a whole.
- Colours and sizes come from `styles/tokens.css`. Tailwind's own are switched
  off, and a test fails on a colour anywhere else.
- `ui/` knows nothing about sooth and imports nothing from `pages/`.
- A status is always a dot and a word. What was last known of a machine that is
  offline is shown greyed out, not as if it were true.
- An error from the server is shown with `ErrorText`, unaltered: no capital, no
  full stop, nothing put behind it. What to do about it is a sentence of ours below.
- `size.mjs` fails the build if the first load is over 80 KB of JavaScript.

## Commands

```sh
cargo run                 # serve (rebuilds static/ from frontend/** if Node is set up)
cargo test --workspace    # v1's unit tests live in-module (#[cfg(test)]); crates/ also have tests/
cargo clippy --workspace --all-targets
cargo fmt --all --check
npm ci && npm run build   # rebuild static/style.css + static/app.js after a frontend/** edit
npm run watch             # sub-second static/ rebuilds while iterating; debug server re-reads per request
scripts/run-dev.sh      # run against a throwaway scratch quadlet dir + its own empty config
```

`justfile` wraps these as `just build|release|test|fmt|fmt-check|lint|check`,
`just frontend|watch-frontend`, `just dev [args...]` (forwards to
`scripts/run-dev.sh`), and `just ci` (reproduces
`.github/workflows/ci.yml` locally). `just --list` shows them all. It's a
convenience wrapper only — the raw commands above are still what actually
runs and remain valid with no `just` installed. `rust-toolchain.toml` pins
`stable` + `rustfmt`/`clippy`, so a bare `rustup`-managed `cargo` already
resolves the right toolchain.

Requires a working `systemctl --user` session bus at runtime (the server
opens `Connection::session()` on startup and exits if it fails).

## Module map (`src/`)

| Path | Responsibility |
|---|---|
| `main.rs` | Startup: load config, connect D-Bus, spawn the status watch + fs watch tasks, serve, cancel tasks on shutdown. Also the `--hash-password` CLI and the `--git-askpass` helper `quadlet::gitsync::git::GitAuth` re-invokes this binary as (see below). |
| `config.rs` | `Config` (figment: defaults → TOML → `SOOTH_` env) and `AppState` (the `Arc`-wrapped handles every handler gets). |
| `error.rs` | `AppError` + `PageError` (full-page) / `FragmentError` (htmx inline) wrappers. The **only** place an error becomes an HTTP response; every handler returns `Result<_, PageError|FragmentError>` and uses `?`. |
| `events.rs` | `DashboardEvent` (`Status { service, status }` / `UnitsChanged` / `GitSyncChanged` / `SelfUpdateChanged` / `ImageTagsChanged`) on an app-wide `broadcast` channel. Independent of `systemd`/`web`. |
| `quadlet/` | Disk side. `discovery` (**recursive** enumerate/parse/load, `find_in_tree`/`list_groups`, recursive fs watch), `parser` (INI → ordered `Section`s, keeps duplicate keys, joins `\`-continued lines like systemd), `model` (`QuadletUnit` incl. `group` + `rel_path()` + `port_notes`, `UnitKind`), `naming` (file name ↔ service name, `valid_stem`, `valid_group`, `compose_rel_path`, `basename`), `writer` (validate + atomic write + generator dry-run, `move_file` / `move_dir` / `delete_dir` — groups are **not** auto-pruned when emptied), `ports` (`PublishPort=` parse + collision detection, plus which pod member a pod port is shown against: a hand assignment (`assigned_ports`, from the unit's `port_notes`) beats `ExposeHostPort=`/image `EXPOSE`, see `ports::serving`; and the ports a `Network=host` container listens on, which have no `PublishPort=`: recorded by hand (`host_ports`, likewise from `port_notes`, gated on `is_host_network`) and returned by `extract` as `PortMapping { host_network: true, .. }` so the Ports table, conflict check, list pills and detail page pick them up with no special path), `portnotes` (sooth's own port bookkeeping -- pod port assignments (`serves`) and host-network ports (`host`) -- in one sidecar, `.sooth/port-notes.toml`, keyed by bare file name; `discovery` attaches each unit's entry as `QuadletUnit::port_notes` on load, `portnotes::update` is the locked atomic read-modify-write. Deliberately **not** in the quadlet files: a git sync `reset --hard`s a synced group's checkout, which would throw a local edit away. Never reloads systemd, since nothing podman reads changes. A unit's entry goes with the unit: `core::delete_unit` drops it, a git sync drops those of the workloads it deletes (`UnitSync::forget_removed`, after the checkout moves; a move between directories keeps them), and removing a sync with its files drops those of every unit in it), `versiontag` (pure: whether an image is *pinned* to a version tag, and which of a registry's tags are newer ones of the same shape -- same leading letters, part count and digit-blind suffix, prereleases never count -- narrowest range first; see `imagetags`), `envfile` (`env/<stem>.env` sidecar + managed `EnvironmentFile=` line patching — **group-independent**, always keyed by stem under `env/`), `install` (`[Install]` section = rootless "enable": `set_enabled` raw-text patch of `WantedBy=default.target`), `gitsync` (a group directory mirrored from a git remote: `git` holds the shell-out wrappers plus `GitAuth` — a configured `Config.github_token` bridged into `git`'s `GIT_ASKPASS` mechanism, via a wrapper script that re-invokes this binary as `sooth --git-askpass <prompt>`, so a token never appears in argv or gets written to a checkout's `.git/config`, and is only ever sent to `https://github.com/...` remotes; `manager` holds `GitSyncManager` — one poll task per configured sync, live add/remove, and on any update that moves the checkout (poll fast-forward, force resync, branch/remote edit) keeps workloads -- containers/pods/kube units, never volumes/networks/images/builds -- in step via `units` (`UnitChanges::from_diff` over `git::changed_files` decides which; `UnitSync` acts on it): running ones whose quadlet the update deletes are stopped *before* the files change; after it, *running or failed* ones whose quadlet or `.d/` drop-in changed are restarted, and added ones are started if they'd be up after a reboot anyway -- autostart-enabled (`UnitStatus::is_autostart_enabled`) or a member of a running pod (the pod's service shows up in the member's computed `WantedBy=`, i.e. `autostart_targets`, because quadlet makes a pod `Wants=` its members). Pods go first, and a member whose pod was (re)started in the same pass is left to it (it's `BindsTo=` the pod), so it isn't restarted twice. A pure move between directories, same blob, is none of these. A fresh clone (`add`, or a poll that finds no checkout) is `UnitSync::plan_clone` over `git::tracked_files`: everything counts as added. See its Gotchas note below. `units::UnitControl` is the object-safe trait over the five systemd calls involved (implemented by `systemd::Client`), so tests drive whole syncs against `units::fake::FakeUnits`, which logs calls in order; `github_token` itself is *not* live -- like most of `Config` it needs a restart to take effect). |
| `selfupdate/` | Checks GitHub Releases for a newer `sooth` binary and downloads it. `mod.rs` holds the config/status types (`UpdateMode::Off\|Notify\|Auto`); `manager` holds `SelfUpdateManager` — one poll task (there's only ever one target: sooth itself), live-reconfigurable, "Check now"/"Download update" wake it early exactly like git-sync's "Sync now". `Notify` mode stops at `UpdateState::ReadyToRestart` once downloaded; installing it is just the Settings page's ordinary Restart button, not a distinct self-update action. `Auto` mode notifies `restart` itself right after downloading. The GitHub API listing, checksum verification, download, and the actual binary swap are all delegated to the `self_update` crate (which uses `self-replace` internally); this module only decides *when* to check and *whether* to download what it finds. See its Gotchas note below on `current_exe`/re-exec. |
| `imagetags/` | Newer version tags for containers *pinned* to one (`quadlet::versiontag`). `ImageTagsManager` (`manager`) is one poll task shaped like `SelfUpdateManager` (live `configure`, "Check now" wakes it) that lists the registry tags (`imageinfo::list_tags`) of every repository a container pins (`pinned_images`, through `.image` quadlets, never `.build`/`localhost/`) and keeps them **in memory** per repository-as-written -- the one deliberate exception to "no cache", since a listing is thousands of tags over several round trips; never on disk. It also lists any not-yet-listed repository on `UnitsChanged` (a new container, or a tag switched onto a new repository; a switch within the same repository is answered from the stored listing), and the row kebab's check re-lists one (`check_image`, no broadcast). `TagsStatus` feeds the Settings card (`templates::imagetags::status_fragment`, its fields in the main settings form). The list rows read it through `core::newer_tags` → `ListContext.tags` → `templates::imagetags::tag_badge`, a `details.menu.menu-start` in each container row's `tag_slot`; its **Switch** posts `{unit}/image-tag` → `core::switch_image_tag`: the tag must be one sooth offered, the line is `refs::image_line` (the container's `Image=`, or its `.image` quadlet's -- refused when that re-tags with `ImageTag=`), refused in a git-synced group; pull first, then `iniedit::replace_value` + atomic write + reload, then restart every user of the line that's running *or failed*. The kebab's `GET {unit}/image-update` answers with the badge too, as an out-of-band swap into `tag_slot`, so the open menu stays open. |
| `systemd/` | D-Bus side. `client` (`org.freedesktop.systemd1.Manager` proxy: start/stop/restart/reload/status + environment get/set/unset; `stop` also watches its job's `JobRemoved` signal and `ResetFailedUnit`s a unit the stop left `failed` -- a container SIGKILLed by `podman rm -f` after its stop timeout exits 137, which systemd counts as a failure), `status` (fetch `UnitStatus` via `Properties.GetAll`), `watch` (subscribe to `PropertiesChanged` for every unit, filter to sooth-managed, re-fetch + broadcast). **No enable/disable D-Bus call**: podman's `.service` units live under a systemd generator dir, which `EnableUnitFiles` rejects ("transient or generated"). "Enable"/"disable" is `quadlet::install::set_enabled` patching the file's `[Install]` section + `client.reload()`. "Enabled" state is **not** read from the file (it can name a target that doesn't exist / isn't in the login path) but from systemd's computed `WantedBy=`/`RequiredBy=` reverse deps — `UnitStatus::is_autostart_enabled` is true iff `default.target` is among them. `UnitFileState` is unusable here: systemd always reports `generated` for these. |
| `secrets.rs` | Podman secrets via `podman secret ls/create/inspect/rm` (the app's third shell-out). `set` pipes values on stdin (never argv, never a temp file, never logged); the only read-back is `reveal` (`inspect --showsecret`), reached solely via the Value column's eye toggle (`frontend/secrets.js`) -- a CSRF-checked `fetch` POST to `/secrets/reveal` answered as `no-store` plain text and set as `textContent`, logged by name only. Set/Replace use one shared `<dialog>` filled from the clicked button's data attributes, so each table row stays a single line. Never render a value into a page otherwise. Saving (checkbox) or `POST /secrets/restart` restarts the consumers that are running *or failed* (stopped ones are left alone); the per-unit outcome travels to the redirected GET as a one-shot session flash, not a query string. `valid_name` (podman's rule, no leading `-`) gates every name passed to a command. Which units *use* a secret is pure `quadlet::refs` (`secret_refs` / `secret_consumers` / `missing_secrets` -- `.container` `Secret=` only; a `.build`'s `Secret=` reads a host file, not the store). Surfaced on `/secrets` (`handlers::secrets`; delete refused while referenced), the container detail page, each Git Sync card (advisory "missing" badge, never affects `SyncState`), each list-table row (`core::missing_refs` → `ListContext.missing`, an "N missing" badge shared with host variables), and the editor insert panel (lazy `GET /secrets/chips`). |
| `registries.rs` | Registry logins, for private images: `podman login --password-stdin` / `podman logout` (another shell-out) against `auth_file()` = `~/.config/containers/auth.json`, **not** podman's default `$XDG_RUNTIME_DIR/containers/auth.json` (tmpfs: gone at reboot, and the units' pulls fail after it). Rootless podman always falls back to the config-dir file, so a login there serves the generated units *and* sooth's own `imageinfo` pulls/checks, none of which pass `--authfile`. `list` reads only the `auths` *keys* of both files (never the values) and gets each username from `podman login --get-login`; a runtime-file entry is flagged session-only, and it shadows a saved one (podman reads that file first), so `login` drops a same-registry runtime entry once the new login is accepted, and `logout` removes the registry from both. `valid_registry` gates the login form; logout only accepts a key one of the files actually holds. Passwords are never logged or rendered. Page: `handlers::registries` (`GET`/`POST /registries`, `POST /registries/logout`, one-shot session flash like Secrets' restart report). |
| `hostenv.rs` | The user manager's `${NAME}` environment. Owns `~/.config/environment.d/50-sooth.conf`; reads other `*.conf` there read-only. Which `${NAME}`s a unit interpolates is pure `quadlet::refs` (`env_refs` / `missing_env` -- any section, any kind, `$$` skipped, minus the unit's own `[Service] Environment=`), checked against the manager's *live* environment (`systemd.environment()`), not the files. `core::RefStores` fetches that and the podman secret list once per request (each only when something references it; `None` = unknown = nothing flagged). Missing ones are flagged on every detail page (`DetailCtx.host_vars`), each Git Sync card, and each list-table row; the links go to `/environment?name=X`, which prefills the add form. |
| `journal.rs` | Shells out to `journalctl --user -u <service> -o json` for the log tail + live follow, parsed into `LogLine`s (`parse_json_line`) that carry each entry's systemd invocation ID (`_SYSTEMD_INVOCATION_ID`, or `USER_INVOCATION_ID` for the manager's own Starting/Stopped messages). `templates::logs` groups lines into runs by it: earlier runs get `.log-old` + a divider, and the "Latest run only" toggle (default on) hides them via CSS; `frontend/logs.js` applies the same marking to live lines. Live lines are `log_line` HTML fragments over SSE, passed through `handlers::logs::normalize_newlines` (`\r`/`\r\n` → `\n`, as the HTML parser does to the initial page) so live and reloaded lines render alike. (`quadlet::gitsync::git` is the app's other shell-out, to `git`.) |
| `imageinfo.rs` | `podman image inspect` for an image's `EXPOSE` ports, and `podman pull` (another shell-out). Inspect is best-effort: any failure (image not pulled, podman missing, timeout) is `None`. A pod member whose image couldn't be inspected (and isn't a `.build`) gets a "Pull image" button: `POST /ports/pull` takes the member's `file_name` (the image is resolved from its quadlet, never from the request), pulls, and answers with the re-rendered `<tbody>` -- a failed pull is a 200 with podman's message inline under that member, since htmx drops non-2xx bodies. Used by the Ports screen and the Services list, both through `core::member_exposure` (each member's `ExposeHostPort=` + its image's `EXPOSE`, image resolved through `.image`/`.build` quadlets by `refs::container_image`, each distinct image inspected once): the Ports screen shows a pod-published port against the pod member(s) that serve its container port (`quadlet::ports::serves`), else against the pod itself when none declares it, unless the port is assigned by hand (the row's assign control, `POST /ports/assign` → `core::assign_pod_port`: exclusive across the pod's members, a `portnotes` write -- no reload, no restart, since podman never sees it), which wins over both. The Ports screen's "Host network" table records a `Network=host` container's ports (`POST /ports/host` → `core::set_host_port`, likewise a `portnotes` write only; it answers with the whole `templates::ports::ports_content`, so a first port brings the ports table in with it, and a bad port comes back as a 200 with an error banner). Each match carries a `ports::Why` (assigned / `ExposeHostPort=` / image `EXPOSE`), rendered by `templates::port_why` as the tooltip on the Ports screen's target and on the Services list's split pills. A pod member's detail page shows that same share as its Ports fact (`core::member_pod_ports` → `templates::member_ports_summary`, refreshed via `/ports?split=1&member=1`), since a member can't publish ports of its own; the Services list's Ports column moves each such port onto the serving member's row and leaves only the unserved ones on the pod (`core::split_pod_ports` → `ports::split_pod_ports`, `ListContext.ports`, refreshed via the per-unit `/ports?split=1`). A pod's detail page still lists all of its own ports. Also the row kebab's image update check (`check_update`): the local image's `RepoDigests`/`Id` against the registry's current manifest via `podman manifest inspect` (an index matches if any per-platform digest is one the local image was pulled as; a single manifest by config digest == local `Id`), a short name asked about as the local tag it resolved to, digest-pinned and `localhost/` images refused. `GET {unit}/image-update` checks (no CSRF, nothing pulled), `POST` pulls then restarts the unit if running *or failed*; both answer with the re-rendered `.menu-update` slot (`templates::image_update_slot`), a failed pull as a 200 with podman's message. The image always comes from the quadlet (`core::pullable_image`, shared with `/ports/pull`). Also `list_tags` (`podman search --list-tags`, a short name qualified through its local tag like `check_update`) for `imagetags`. |
| `web/routes.rs` | Router assembly. `mount_unit_routes` registers the shared per-unit routes (detail/actions/start/…/image-update/image-tag/edit/delete/**move**/logs) at **six** prefixes: `/containers /pods /volumes /networks /images /units`. Plus the group-directory routes (`handlers::groups` → `core::*group*`): `POST /groups` (`mkdir` an empty group, or a subgroup with a `parent` field), `/groups/move` (re-parent), `/groups/rename` (rename the leaf), `/groups/delete` (rmdir — refused while any unit lives under it). And the Git Sync routes (`handlers::gitsync` → `GitSyncManager`): `GET /git-sync` (page) + `POST` (add), `/git-sync/rows` (status fragment), `/git-sync/branches` (the add/Edit forms' branch picker: `git ls-remote` of the posted `remote`, CSRF-checked since it contacts that URL, a failed listing answered as a 200 text-box fallback), `/git-sync/{sync,force,delete}` — each takes its target `group` from the POST body, not a `{group}` path segment, since a nested group's `/` can't live in one. The self-update routes (`handlers::selfupdate` → `SelfUpdateManager`) live under `/settings/self-update` instead of a dedicated page (there's exactly one target, unlike git-sync's arbitrary-many groups): `GET`/`POST` (card fragment + save), `/self-update/check`, `/self-update/download`. Installing a downloaded update posts to the existing `/settings/restart`, not a self-update-specific route. The pinned-tag card's `GET /settings/image-tags` (status fragment) and `POST /settings/image-tags/check` (`handlers::imagetags`) sit beside them; its settings save with the main form. The Secrets routes (`handlers::secrets`): `GET`/`POST /secrets` (page + set/replace, optional `restart`), `/secrets/delete`, `/secrets/restart`, `/secrets/reveal` (plain-text value, `no-store`), and `GET /secrets/chips` (editor insert-panel fragment) -- each takes the secret `name` from the POST body. The Registries routes (`handlers::registries`): `GET`/`POST /registries` (page + log in; a row's Update is a GET form prefilling `?registry=&username=`) and `/registries/logout`, which takes the `registry` from the POST body. |
| `web/core.rs` | Kind-agnostic business logic (`execute_action`, `create_unit`, `edit_unit`, `delete_unit`, `move_unit`, `load_units_for_kinds`) + `section_path` / `section_index_path` / `unit_url` — the single source of truth for turning a unit into a URL. |
| `web/handlers/` | Thin Axum handlers. Most kinds share one implementation; only `services` (the `/` home = Containers + Pods) and `list` (Volumes/Networks/Images/all) differ, and only by a `ListSpec`. `raw_create` is the one create path for every section. |
| `web/sse.rs` | `/events` stream: renders `DashboardEvent`s as named SSE events (`status-{service}` carries a badge fragment; `units-changed` / `any-status` are `"1"` pings that trigger htmx re-fetches). |
| `web/assets.rs` | `/static/*` from `rust-embed` (baked in for release, read from disk in debug). Content-hash ETag + `Cache-Control: no-cache`. |
| `web/templates/` | `maud` render functions. `mod.rs` has the shell/sidebar (`NavItem`) and shared widgets; sibling modules are per-section. |

## Conventions and invariants

- **File name vs service name.** A quadlet is addressed in URLs by its
  *file name* (`web.container`); systemd is addressed by its *service name*
  (`web.service`, from `naming::service_name`). Never mix them. All
  unit→URL construction goes through `web/core.rs` so this stays structurally
  hard to get wrong.
- **File name vs on-disk path.** A unit may sit in a group subdirectory, so
  its disk path is `<group>/<file_name>` (`QuadletUnit::rel_path()`), but the
  *bare file name* is still the unique key (podman requires it unique
  tree-wide) — URLs, CSS ids, and `discovery::load_by_name` all key off the
  basename. Anything that *writes* (`writer::*`, `core::edit/delete/move`)
  must use `rel_path()`, not `file_name`, or it lands in the wrong directory.
  Group changes go through `core::move_unit` (a rename + reload; the service
  is unchanged). The row menu's move form and the table drag-and-drop
  (`frontend/dragdrop.js`) post `/…/move` over htmx and rely on the
  `units-changed` SSE refresh — only the *detail-page* move redirects. Group
  directories are first-class and **user-managed**: emptying one (moving or
  deleting its last unit) does **not** delete it. `discovery::list_groups`
  walks dirs (not just files) so an empty group still renders as a
  (drop-target) collapsible section in the Directories layout; the group-header ⋯ menu and drag re-parent
  drive `/groups/{move,rename,delete}` (delete refused while units remain).
  `writer::move_dir` renames the directory with every unit inside keeping its
  service name; `core::move_group_dir` rejects a move into the group itself or
  a subgroup. A git-synced group (`quadlet::gitsync`) is a partial exception
  to "user-managed": `core::synced_destination`/`synced_source` still reject
  filing a unit into one, or moving/renaming an *ancestor or descendant* of
  one (either would fight the next sync or orphan `GitSyncConfig.group`'s
  path tracking) — but the synced directory itself **can** be moved/renamed,
  via `core::is_synced_group` routing `move_group_dir`/`rename_group` through
  `GitSyncManager::move_group` instead of a bare `writer::move_dir`: it pauses
  the sync's poll task, moves the checkout, updates the persisted
  `GitSyncConfig.group` to match (restoring the original config on any
  failure, rather than leaving the sync stopped or disk/config disagreeing),
  then respawns it under the new key. `templates::list::ListContext` carries
  both the full group list and the synced subset into the list templates so
  the table can preview the "can't file into / can't move a non-owning
  ancestor" rule client-side (`dragdrop.js`'s `isSyncedTarget` guard, which
  only ever gates *drop targets* — a synced group's own header still gets a
  drag grip like any other, since dragging it *is* now allowed) — the server
  check is still the authoritative one.
- **Two list layouts, Pods and Directories.** Every list table renders as a
  branch tree in one of two `templates::list::ListView`s, picked from the
  toolbar (`?view=pods|dirs`) and kept **in the session**
  (`handlers::list::resolve_list_view`) so the `/rows` refresh on
  `units-changed` redraws the same layout. Every list handler loads pods on
  top of its `ListSpec::kinds` (`templates::list::with_pods`).
  - *Pods* (default): `templates::list::PodTree` hangs each unit
    `refs::owning_pod` assigns to a listed pod under that pod's trunk row (a
    container via `Pod=`, a volume/network/image/build only when *every*
    consumer belongs to that one pod). Everything else hangs off a synthetic
    "Standalone" trunk (`data-pod=":standalone"`), omitted when the table has
    no pod trunks at all. A resource with no single owner but some consuming
    pods (`refs::consuming_pods`) also gets a link-only `tr.tree-leaf` under
    each of them -- no status badge, menu or grip, since a unit's live badge
    must render exactly once per table (its SSE id stays unique). No group
    sections and no drag-and-drop here: rows carry no `data-move-url`, and
    `dragdrop.js` also bails unless `data-view="dirs"`. A row's folder shows
    as a chip instead.
  - *Directories*: the group sections (below), units flat inside them, a pod
    member carrying a chip naming its pod. Pods outside the table's kinds
    aren't drawn. "Add group" and drag-and-drop live only here.

  Both layouts draw branch connectors from server-computed `Rails` (one
  `.rail` column per tree level; `DirShape` works them out for nested
  groups), not CSS indentation. Trunk rows carry `data-pod`, children
  `data-pod-member`; `frontend/podtree.js` collapses them with its own
  `pod-collapsed` class (trunks start expanded, groups collapsed) and
  re-counts each pod's "N/M running" from its members' badges after every
  swap. Each row starts with a `kind_dot` (no Kind/Type column); a
  container's second line links its volume/network/image quadlets
  (`refs::container_resources`).
- **One implementation, six mount points.** Per-unit behavior does not vary
  by kind — don't add kind-specific handler modules. The detail page
  dispatches on `unit.kind` (the loaded unit's real kind, not the URL
  prefix) inside `handlers/detail.rs`.
- **Edits patch `QuadletUnit.raw` as text**, never re-serialize the parsed
  model — comments and formatting sooth didn't touch must survive. See
  `envfile::patch_environment_file` for the pattern.
- **All writes atomic**: temp file in the same dir → `fsync` → `rename`.
  `writer::write_atomic` and `hostenv`/`envfile` all do this. Validation
  (`writer::validate`, incl. the generator dry-run) runs *before* any write.
- **After any quadlet create/edit/delete**: `systemd.reload()` (daemon-reload
  equivalent) then broadcast `UnitsChanged`. `core::*` already do this.
- **CSRF**: every mutating form carries `csrf_token`; verify with
  `auth::csrf::verify` before touching disk. `raw_create`/`edit_delete`
  verify early because they write the env sidecar before calling `core::*`.
  `/validate` is deliberately *not* CSRF-checked (no state change).
- **No panics in request paths.** `main.rs` sets
  `#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]`.
  Use `?` and the error types. `.unwrap()` is fine in `#[cfg(test)]`.
- **Errors**: return `AppError` variants; pick `PageError` for navigation
  routes and `FragmentError` for htmx action routes. Client-ish quadlet
  errors (`Validation`, `GeneratorRejected`) are `is_client_error()` — those
  redisplay the form with the message and a 422, not a generic error page.
- Tests are colocated `#[cfg(test)] mod tests` blocks. `tempfile` for
  anything touching disk. Keep the pure modules (`parser`, `naming`,
  `ports`, `envfile`) free of D-Bus/HTTP so they stay unit-testable.

## Frontend

- Entry point `frontend/main.js` → `static/app.js` (esbuild, IIFE). Bundles
  htmx, its SSE extension, and CodeMirror 6. `frontend/styles.css` →
  `static/style.css` (Tailwind v4; classes are scanned from
  `src/web/templates`).
- Progressive enhancement only: `initTheme/Filter/Groups/PodTree/Nav/Menus/Tooltips/Logs/Editors/EnvVars/Secrets`.
  The DOM-scanning ones are idempotent and re-run on `htmx:afterSwap`.
- The code editor (`frontend/editor.js`) keeps the underlying `<textarea>` in
  sync so a normal form submit still carries `contents`, and debounce-posts
  to `/validate` (same check as the write path).
- `static/style.css` and `static/app.js` are **committed**. If you change
  `frontend/**`, run `npm run build` and commit the regenerated assets — CI
  fails on a stale `static/`.

## Gotchas

- The SSE handlers (`/events`, `.../logs/stream`) are otherwise-infinite
  streams. They race against `AppState.shutdown` and end when it flips —
  without that, graceful shutdown waits forever on an open browser tab.
- The status-watch and fs-watch tasks loop forever; `main.rs` must
  `.abort()` them on shutdown or `Runtime::drop` hangs and the process never
  exits despite logging that it did.
- `systemd::watch` opens its **own** D-Bus connection — reading raw messages
  off the shared one races zbus's reply dispatcher and can swallow a method
  reply, hanging a concurrent `StartUnit`.
- `discovery::watch` filters inotify events to real content changes
  (`is_content_change`) *and* to paths `load_all` would surface
  (`is_watched_path` — not under `env/` / `*.d` / a dot-path): sooth reads
  these files on every render, and treating reads or sidecar writes as
  changes would make it trigger `daemon-reload` + full UI refresh on its own
  traffic. The watch is **recursive** (group subdirectories).
- The status watch fires for *every* user unit on the bus (the desktop
  session's churn). `discovery::has_quadlet_for_service` gates it to
  sooth-managed units before any broadcast — it now walks the group tree
  each call, which is fine only because the tree is tiny.
- `.sooth/` (the `portnotes` file) sits inside `quadlet_dir` too, invisible
  to `discovery` and its watch because it's a dot-dir -- so a write to it
  doesn't refresh the UI by itself; `core::*` broadcast `UnitsChanged`.
  It must stay outside every git-synced group, which `naming::valid_group`
  guarantees (no dot segments).
- `env/` (the sidecar dir) sits inside `quadlet_dir` but is invisible to
  `discovery` (which skips it, `*.d`, and dot-dirs while recursing, and only
  matches the 7 quadlet extensions) and to the podman generator — keep it
  that way. The sidecar is never moved when a unit changes group.
- `quadlet::gitsync::manager`'s poll tasks loop forever too, like the
  status-watch/fs-watch tasks above — `main.rs` calls `git_sync.abort_all()`
  alongside `.abort()`ing those. It deliberately does **not** broadcast
  `UnitsChanged` itself after a sync: its writes land inside `quadlet_dir`
  exactly like an external edit, so `discovery::watch` + the existing
  fs-watch task already reload and refresh the UI for it. The exception is
  `UnitSync`, which has to order systemd calls around the file change:
  `stop_removed` runs (and waits for each stop to finish) *before* the
  checkout moves, because once any reload sees the quadlet gone systemd only
  has a "not-found" unit with none of podman's `ExecStop`/cleanup commands;
  `reload_and_apply` calls `systemd.reload()` itself before restarting or
  starting anything, because the fs-watch reload is debounced and unordered
  relative to them (restarting first would bring the old definition back
  up, and an added unit isn't loaded at all yet). It reloads only then --
  don't add a reload to the nothing-to-restart-or-start path.
- `main::run` captures `std::env::current_exe()` **exactly once**, at
  startup, into `exe_path`, and `reexec` takes that same value as a
  parameter instead of calling `current_exe()` itself. Never change this back
  to re-deriving the path at re-exec time: once `selfupdate` has renamed a
  freshly downloaded binary over the running binary's own path,
  `/proc/self/exe` for *this* still-running (now-unlinked) process resolves
  to `"<path> (deleted)"` — a string naming no real file. This is real, not
  theoretical — verified directly on this host: a plain `mv` over a running
  process's own executable makes `std::env::current_exe()` return the
  `(deleted)` form immediately. `reexec` re-resolving the path at shutdown
  time would then fail outright after every self-update, even though the
  file actually sitting at `exe_path` is perfectly fine to exec.
  `selfupdate` itself doesn't need this same care for its *own* swap: the
  `self_update`/`self-replace` crates resolve `current_exe()` internally, but
  do so before any swap has happened in this process's lifetime, which is
  the one case where a fresh resolution is still correct.
- `selfupdate::manager`'s poll task loops forever too, like the others above
  — `main.rs` calls `self_update.abort()` alongside them. Unlike git-sync, a
  successful download doesn't touch `quadlet_dir` at all. Only `Auto` mode
  calls `restart.notify_one()` itself; `Notify` mode stops at
  `ReadyToRestart` and the card's "Install and restart" button posts
  straight to the existing `/settings/restart` action -- there is no
  separate self-update-specific restart mechanism either way.
- `imagetags::manager`'s poll task loops forever too -- `main.rs` calls
  `image_tags.abort()` alongside the others. A respawn (settings saved)
  doesn't re-list early: the loop waits out what's left of the interval
  since the last full pass.
- The list tables' first cell trims its tree rails with `overflow: clip`,
  **not** `clip-path`: a clip-path also clips `position: fixed`
  descendants, which traps the newer-tag badge's menu panel (`menu.js`
  positions it fixed) under the rows below it.

## Releasing

Trigger is a push to the protected `release` branch (or a manual "Run
workflow" against it, to retry) -- never a tag push, and never an ordinary
push/merge to `main`. The only path onto `release` is a PR from `main`;
never commit to it directly, and never target it from anywhere but `main`,
or the two branches can end up with the same content merged in a different
order.

`.github/workflows/release.yml` jobs, in dependency order:
- `test`: fmt/clippy/test, mirroring `ci.yml`'s `rust` job. Redundant with
  branch protection requiring `ci.yml` green before a merge, deliberately --
  never trust protection alone (misconfigurable, admin-bypassable) to gate
  what ships.
- `version`: reads `Cargo.toml`'s `version` (no tag to type by hand -- this
  is what a push to `release` replaces `git tag && git push` with) and GETs
  `/repos/<owner>/<repo>/releases/tags/v<version>`; a 200 sets
  `already_released`, making the run a **safe no-op** (e.g. a version-bump-less
  merge, or a retry after a partial failure) rather than a re-publish or a
  failure.
- `build`: two native jobs, no cross-compilation (a GitHub-hosted ARM64
  runner builds that target directly), shipping the raw binary per
  target, no archive. On `v2-small` that is v2's `sooth2`, as `sooth2-amd64` and
  `sooth2-arm64`: v1's `self_update` (see `crate::selfupdate`) matches an asset by
  the target triple as a substring of its name, and must not find one.
- `publish`: uploads the binaries plus a `SHA256SUMS` file via
  `softprops/action-gh-release`, passing `tag_name`/`target_commitish`
  explicitly (this action creates the tag itself, against the exact commit
  that triggered the run -- no separate `git tag` step needed).
  `generate_release_notes` is deliberately left off -- GitHub's
  generate-release-notes endpoint 500s unreliably, especially with no prior
  tag to diff against (this bit the very first release; see the
  `fix(release)` commit that removed it).

**One-time setup this repo needs** (Settings -> Branches -> Add branch
protection rule -> pattern `release`): require a pull request before
merging, require status checks to pass before merging (select `ci.yml`'s
`frontend` and `rust` jobs), and leave force-pushes/deletions disallowed.
Doable via the `PUT /repos/{owner}/{repo}/branches/release/protection` REST
endpoint (or `gh api` against it) instead of the UI -- check GitHub's
current branch-protection API docs for the exact JSON shape rather than
assuming a remembered one, since this isn't something to get subtly wrong.

## Commit style

Conventional commits with a scope: `feat(web): …`, `fix(web): …`,
`build(frontend): …`, `docs: …`. Do not commit, merge, or push unless the
user explicitly asks.
