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

## Commands

```sh
cargo run                 # serve (rebuilds static/ from frontend/** if Node is set up)
cargo test                # unit tests live in-module (#[cfg(test)]); no integration suite
cargo clippy --all-targets
cargo fmt --check
npm ci && npm run build   # rebuild static/style.css + static/app.js after a frontend/** edit
npm run watch             # sub-second static/ rebuilds while iterating; debug server re-reads per request
scripts/run-dev.sh      # run against a throwaway scratch quadlet dir + its own empty config
```

`justfile` wraps these as `just build|release|test|fmt|fmt-check|lint|check`,
`just frontend|watch-frontend`, `just dev [args...]` and `just dev-fleet [args...]` (`--with-agent`: a `sooth --agent` over the same scratch dir with its own config in `.sooth-dev/agent/`, paired once via `--pair-code`/`--link-add` as "Dev agent", so Services lists each unit twice; `--ssh` adds a throwaway `sshd` on port+2 under `.sooth-dev/agent/sshd` that lets in only `sooth --ssh-key`, and pairs "Dev agent (SSH)" at `ssh://<you>@127.0.0.1:<port+2>` instead) (forward to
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
| `quadlet/` | Disk side. `discovery` (**recursive** enumerate/parse/load, `find_in_tree`/`list_groups`, recursive fs watch), `parser` (INI → ordered `Section`s, keeps duplicate keys), `model` (`QuadletUnit` incl. `group` + `rel_path()` + `port_notes`, `UnitKind`), `naming` (file name ↔ service name, `valid_stem`, `valid_group`, `compose_rel_path`, `basename`), `writer` (validate + atomic write + generator dry-run, `move_file` / `move_dir` / `delete_dir` — groups are **not** auto-pruned when emptied), `ports` (`PublishPort=` parse + collision detection, plus which pod member a pod port is shown against: a hand assignment (`assigned_ports`, from the unit's `port_notes`) beats `ExposeHostPort=`/image `EXPOSE`, see `ports::serving`; and the ports a `Network=host` container listens on, which have no `PublishPort=`: recorded by hand (`host_ports`, likewise from `port_notes`, gated on `is_host_network`) and returned by `extract` as `PortMapping { host_network: true, .. }` so the Ports table, conflict check, list pills and detail page pick them up with no special path), `portnotes` (sooth's own port bookkeeping -- pod port assignments (`serves`) and host-network ports (`host`) -- in one sidecar, `.sooth/port-notes.toml`, keyed by bare file name; `discovery` attaches each unit's entry as `QuadletUnit::port_notes` on load, `portnotes::update` is the locked atomic read-modify-write. Deliberately **not** in the quadlet files: a git sync `reset --hard`s a synced group's checkout, which would throw a local edit away. Never reloads systemd, since nothing podman reads changes. A unit's entry goes with the unit: `core::delete_unit` drops it, a git sync drops those of the workloads it deletes (`UnitSync::forget_removed`, after the checkout moves; a move between directories keeps them), and removing a sync with its files drops those of every unit in it), `versiontag` (pure: whether an image is *pinned* to a version tag, and which of a registry's tags are newer ones of the same shape -- same leading letters, part count and digit-blind suffix, prereleases never count -- narrowest range first; see `imagetags`), `envfile` (`env/<stem>.env` sidecar + managed `EnvironmentFile=` line patching — **group-independent**, always keyed by stem under `env/`), `install` (`[Install]` section = rootless "enable": `set_enabled` raw-text patch of `WantedBy=default.target`), `gitsync` (a group directory mirrored from a git remote: `git` holds the shell-out wrappers plus `GitAuth` — a configured `Config.github_token` bridged into `git`'s `GIT_ASKPASS` mechanism, via a wrapper script that re-invokes this binary as `sooth --git-askpass <prompt>`, so a token never appears in argv or gets written to a checkout's `.git/config`, and is only ever sent to `https://github.com/...` remotes; `manager` holds `GitSyncManager` — one poll task per configured sync, live add/remove, and on any update that moves the checkout (poll fast-forward, force resync, branch/remote edit) keeps workloads -- containers/pods/kube units, never volumes/networks/images/builds -- in step via `units` (`UnitChanges::from_diff` over `git::changed_files` decides which; `UnitSync` acts on it): running ones whose quadlet the update deletes are stopped *before* the files change; after it, *running or failed* ones whose quadlet or `.d/` drop-in changed are restarted, and added ones are started if they'd be up after a reboot anyway -- autostart-enabled (`UnitStatus::is_autostart_enabled`) or a member of a running pod (the pod's service shows up in the member's computed `WantedBy=`, i.e. `autostart_targets`, because quadlet makes a pod `Wants=` its members). Pods go first, and a member whose pod was (re)started in the same pass is left to it (it's `BindsTo=` the pod), so it isn't restarted twice. A pure move between directories, same blob, is none of these. A fresh clone (`add`, or a poll that finds no checkout) is `UnitSync::plan_clone` over `git::tracked_files`: everything counts as added. See its Gotchas note below. `units::UnitControl` is the object-safe trait over the five systemd calls involved (implemented by `systemd::Client`), so tests drive whole syncs against `units::fake::FakeUnits`, which logs calls in order; `github_token` itself is *not* live -- like most of `Config` it needs a restart to take effect). |
| `selfupdate/` | Checks GitHub Releases for a newer `sooth` binary and downloads it; `update_once(repo, ..)` is the mode-independent one-shot an agent runs when a hub asks it to update. `mod.rs` holds the config/status types (`UpdateMode::Off\|Notify\|Auto`); `manager` holds `SelfUpdateManager` — one poll task (there's only ever one target: sooth itself), live-reconfigurable, "Check now"/"Download update" wake it early exactly like git-sync's "Sync now". `Notify` mode stops at `UpdateState::ReadyToRestart` once downloaded; installing it is just the Settings page's ordinary Restart button, not a distinct self-update action. `Auto` mode notifies `restart` itself right after downloading. The GitHub API listing, checksum verification, download, and the actual binary swap are all delegated to the `self_update` crate (which uses `self-replace` internally); this module only decides *when* to check and *whether* to download what it finds. See its Gotchas note below on `current_exe`/re-exec. |
| `imagetags/` | Newer version tags for containers *pinned* to one (`quadlet::versiontag`). `ImageTagsManager` (`manager`) is one poll task shaped like `SelfUpdateManager` (live `configure`, "Check now" wakes it) that lists the registry tags (`imageinfo::list_tags`) of every repository a container pins (`pinned_images`, through `.image` quadlets, never `.build`/`localhost/`) and keeps them **in memory** per repository-as-written -- the one deliberate exception to "no cache", since a listing is thousands of tags over several round trips; never on disk. It also lists any not-yet-listed repository on `UnitsChanged` (a new container, or a tag switched onto a new repository; a switch within the same repository is answered from the stored listing), and the row kebab's check re-lists one (`check_image`, no broadcast). `TagsStatus` feeds the Settings card (`templates::imagetags::status_fragment`, its fields in the main settings form). The list rows read it through `core::newer_tags` → `ListContext.tags` → `templates::imagetags::tag_badge`, a `details.menu.menu-start` in each container row's `tag_slot`; its **Switch** posts `{unit}/image-tag` → `core::switch_image_tag`: the tag must be one sooth offered, the line is `refs::image_line` (the container's `Image=`, or its `.image` quadlet's -- refused when that re-tags with `ImageTag=`), refused in a git-synced group; pull first, then `iniedit::replace_value` + atomic write + reload, then restart every user of the line that's running *or failed*. The kebab's `GET {unit}/image-update` answers with the badge too, as an out-of-band swap into `tag_slot`, so the open menu stays open. |
| `systemd/` | D-Bus side. `client` (`org.freedesktop.systemd1.Manager` proxy: start/stop/restart/reload/status + environment get/set/unset; `stop` also watches its job's `JobRemoved` signal and `ResetFailedUnit`s a unit the stop left `failed` -- a container SIGKILLed by `podman rm -f` after its stop timeout exits 137, which systemd counts as a failure), `status` (fetch `UnitStatus` via `Properties.GetAll`), `watch` (subscribe to `PropertiesChanged` for every unit, filter to sooth-managed, re-fetch + broadcast). **No enable/disable D-Bus call**: podman's `.service` units live under a systemd generator dir, which `EnableUnitFiles` rejects ("transient or generated"). "Enable"/"disable" is `quadlet::install::set_enabled` patching the file's `[Install]` section + `client.reload()`. "Enabled" state is **not** read from the file (it can name a target that doesn't exist / isn't in the login path) but from systemd's computed `WantedBy=`/`RequiredBy=` reverse deps — `UnitStatus::is_autostart_enabled` is true iff `default.target` is among them. `UnitFileState` is unusable here: systemd always reports `generated` for these. |
| `secrets.rs` | Podman secrets via `podman secret ls/create/inspect/rm` (the app's third shell-out). `set` pipes values on stdin (never argv, never a temp file, never logged); the only read-back is `reveal` (`inspect --showsecret`), reached solely via the Value column's eye toggle (`frontend/secrets.js`) -- a CSRF-checked `fetch` POST to `/secrets/reveal` answered as `no-store` plain text and set as `textContent`, logged by name only. Set/Replace use one shared `<dialog>` filled from the clicked button's data attributes, so each table row stays a single line. Never render a value into a page otherwise. Saving (checkbox) or `POST /secrets/restart` restarts the consumers that are running *or failed* (stopped ones are left alone); the per-unit outcome travels to the redirected GET as a one-shot session flash, not a query string. `valid_name` (podman's rule, no leading `-`) gates every name passed to a command. Which units *use* a secret is pure `quadlet::refs` (`secret_refs` / `secret_consumers` / `missing_secrets` -- `.container` `Secret=` only; a `.build`'s `Secret=` reads a host file, not the store). Surfaced on `/secrets` (`handlers::secrets`; delete refused while referenced), the container detail page, each Git Sync card (advisory "missing" badge, never affects `SyncState`), each list-table row (`core::missing_refs` → `ListContext.missing`, an "N missing" badge shared with host variables), and the editor insert panel (lazy `GET /secrets/chips`). Across machines (`handlers::secrets_fleet`): `Machine::secrets` (names and dates, agent `GET /api/v1/secrets`, any paired hub) and `Machine::set_secret` (agent `PUT /api/v1/secrets/{name}` with `api::SecretValue {value, replace, restart}`, Full only, whose `Debug` hides the value; answers `api::SecretRestarts`). `machine::local::restart_secret_users` is the one restart-the-users routine, shared by the hub's page and the agent. With machines paired, the page asks each for names and units (`secrets_fleet::columns`), and the pure `matrix` makes a `Row` per secret with a `Cell::{Set, Missing, Absent, Queued, Unknown}` per machine; the Add form and the dialog carry `place-<key>` checkboxes (`choices`; read-only and version-gap machines disabled), and `set_on` sets on each ticked machine, queueing for one that isn't answering (or stops answering mid-call) through `Fleet::queue_secret`. The outcome per machine reaches the next page as a session flash (`FleetReport`). The queue is `fleet::secret_queue::SecretQueue`: `secret-queue.json` beside the config, 0600 via `link::write_private`, latest value per machine and name, removed when empty; `Fleet::deliver_queued_secrets` (run by `fleet::monitor` after each round) sends each with `replace` to machines that answered, have Full access and no version gap, drops one the machine refuses with a 422, and `Fleet::remove` forgets a machine's entries. |
| `registries.rs` | Registry logins, for private images: `podman login --password-stdin` / `podman logout` (another shell-out) against `auth_file()` = `~/.config/containers/auth.json`, **not** podman's default `$XDG_RUNTIME_DIR/containers/auth.json` (tmpfs: gone at reboot, and the units' pulls fail after it). Rootless podman always falls back to the config-dir file, so a login there serves the generated units *and* sooth's own `imageinfo` pulls/checks, none of which pass `--authfile`. `list` reads only the `auths` *keys* of both files (never the values) and gets each username from `podman login --get-login`; a runtime-file entry is flagged session-only, and it shadows a saved one (podman reads that file first), so `login` drops a same-registry runtime entry once the new login is accepted, and `logout` removes the registry from both. `valid_registry` gates the login form; logout only accepts a key one of the files actually holds. `make_permanent` moves a session-only entry into the saved file as it is (pure `move_entry` over the JSON, never decoding the credentials; saved file written first, both via `link::write_private`). Passwords are never logged or rendered. Page: `handlers::registries` (`GET`/`POST /registries`, `POST /registries/logout`, `POST /registries/permanent`, one-shot session flash like Secrets' restart report). Across machines (`handlers::registries_fleet`): `Machine::{registries, registry_login, registry_logout, registry_make_permanent}` (agent `GET /api/v1/registries`, any paired hub; `POST /api/v1/registries` with `api::RegistryCredentials`, whose `Debug` hides the password, and `POST /api/v1/registries/{logout,permanent}` with `api::RegistryChoice`, Full only -- the name travels in the body since it can hold `/`). With machines paired the page asks each for its logins (`columns`), the pure `matrix` makes a `Row` per registry with a `Cell::{In {user, saved, session}, Absent, Unknown}` per machine, the login form carries `place-<key>` checkboxes (`fleet_pick::choices`: read-only, not answering and version-gap machines disabled -- no queue for passwords), and `run_on` does an `Act::{Login, Logout, MakePermanent}` on each picked machine at once; the logout/permanent forms take an optional `place`. `registries::check_login` turns a bad form down once before any machine is asked. The outcome per machine reaches the next page as `Flash::Fleet(Report)`; a login that failed everywhere redisplays the form instead. |
| `hostenv.rs` | The user manager's `${NAME}` environment. Owns `~/.config/environment.d/50-sooth.conf`; reads other `*.conf` there read-only. Which `${NAME}`s a unit interpolates is pure `quadlet::refs` (`env_refs` / `missing_env` -- any section, any kind, `$$` skipped, minus the unit's own `[Service] Environment=`), checked against the manager's *live* environment (`systemd.environment()`), not the files. `core::RefStores` fetches that and the podman secret list once per request (each only when something references it; `None` = unknown = nothing flagged). Missing ones are flagged on every detail page (`DetailCtx.host_vars`), each Git Sync card, and each list-table row; the links go to `/environment?name=X`, which prefills the add form (`&value=` and `&on=<machine keys>` too, from the machine grid). Across machines (`handlers::hostenv_fleet`): `Machine::host_vars` (agent `GET /api/v1/hostenv`, any paired hub) answers `hostenv::HostVar {name, file, managed, live, used_by}` for the names configured or referenced there only (`hostenv::merge`), so nothing else of the manager's environment leaves the machine; `Machine::{set_host_var, unset_host_var}` (agent `PUT`/`DELETE /api/v1/hostenv/{name}`, Full only, `api::HostVarValue` in, `api::HostVarApplied {live}` out) go through `machine::local::{set_host_var, unset_host_var}`, the one routine for this hub's page and an agent (`hostenv::check` first; unset refuses a name sooth's drop-in doesn't hold). With machines paired the page asks every machine, this hub included, through `columns`; the pure `matrix` makes a `Row` per name with a `Cell::{Value {value, pending, managed, users}, Missing, Absent, Unknown}` per machine, `Row::agreement` (`Same` / `Different(n)` / `Unset`), `missing_on`, `common_value` and `suggested`. The add form's `place-<key>` checkboxes come from `fleet_pick::choices` (shared with Registries: read-only, not answering and version-gap machines disabled, nothing queued), `run_on` does an `Act::{Set, Unset}` on each, the remove form takes an optional `place`, and the outcome per machine reaches the next page as a session flash (`Report`); a set that failed everywhere redisplays the form. |
| `machine/` | One machine, wherever it is. `Machine` is an enum (not a trait object) over `local::LocalMachine` (disk + systemd D-Bus + `journalctl`), `remote::RemoteMachine` (an agent's API over `reqwest` with mutual TLS) and, in tests, `fake::FakeMachine`. It covers `facts`, `records`/`units` (all units, status only for the asked-for kinds), `status`, `act` (`Action::{Start,Stop,Restart}`), `logs`, and the writes `create_unit` (a new file under a group, refused if the name is taken anywhere in the tree; a Container/Build's `env` pairs become its sidecar and managed `EnvironmentFile=`, rolled back if the file is refused), `write_unit` (new text for an existing file, in its group, validated by `writer::write_atomic`), `move_unit` (to a group) and `delete_unit` (also drops port notes and a Container/Build env sidecar). `LocalMachine`'s writes are what an agent runs for a hub; the hub's own pages still write through `web::core` (CSRF, Git Sync guards, events). Units cross the wire as `UnitRecord {file_name, group, raw, status}` and are re-parsed on arrival (`into_unit`, which re-checks the name and group like discovery does), so templates only ever see a `QuadletUnit`. `api::router` is the agent side, behind `link::listener::TlsListener` (handlers read the caller's certificate through `ConnectInfo<Peer>`): `hello` and `POST pair` are open to any client certificate; everything else (`info`, `units`, `units/{file}/{status,logs,start,stop,restart}`, `POST units` (`api::NewUnit`), `PUT`/`DELETE units/{file}`, `POST units/{file}/move`, `GET units/{file}/env`, `GET secrets`, `PUT secrets/{name}`, `GET`/`POST registries`, `POST registries/{logout,permanent}`, `GET hostenv`, `PUT`/`DELETE hostenv/{name}`, `DELETE pair`) needs a hub pinned in `link::trust::HubStore`, and start/stop/restart, the four writes, `env`, setting a secret, the registry changes and the host variable changes need its `Permission::Full`. A bad quadlet answers 422 with the bare reason (no "not valid" heading, which the hub adds). Errors are `{"error"}` with `AppError::status()`; `RemoteMachine` maps 404/422 back to `NotFound`/`Validation` and the rest to `AppError::Remote` (502). `remote::probe` (learn the agent's fingerprint without trusting it) and `remote::pair` (send the code over a connection pinned to it) are the pre-link calls. `AppState.machine` is this host: `core::load_units_and_siblings`, `execute_action`'s start/stop/restart, the initial log tail and the Overview/Machine facts go through it; writes and the live log follow still go to `quadlet_dir`/`journalctl` directly. `main::run_agent` (`sooth --agent`) serves only `api::router` -- no UI or sessions; its background tasks are its `SelfUpdateManager` and the systemd and quadlet-directory watches (`main::watch_quadlets`, shared with the hub), which feed `ApiState.events` for `GET /api/v1/events` (SSE of JSON `MachineChange`, keep-alive every 15 s, ended on shutdown via `ApiState.shutdown`). `remote.rs`'s tests run the real router over a `FakeMachine` behind the real TLS listener on a loopback port (`spawn_agent`), pairing through a code. |
| `link/` | How machines trust each other. `Identity` is this sooth's P-256 key + self-signed certificate (`rcgen`), made on first start in `link/` beside the config file (`key.pem` 0600); `Fingerprint` is SHA-256 of the certificate DER. No CA, no hostnames: `verify::PinnedServer` (hub side) accepts exactly the pinned fingerprint -- or, unpinned, any, recording it for the person to confirm -- and `verify::AnyClient` (agent side) requires a client certificate but leaves the who-may-do-what to the API. Handshake signatures are still checked. All configs name `aws_lc_rs` explicitly (`link::provider`), since more than one rustls provider is compiled in. `listener::TlsListener` is an `axum::serve::Listener` that does handshakes in their own tasks (10 s timeout) and yields a `Peer {addr, fingerprint}`. `trust::HubStore` is the agent's pinned hubs (`hubs.toml`) and its single pairing code (`pair-code.toml`, written by `sooth --pair-code` or at agent startup when no hub is paired): 10 minutes, one use, cancelled after 10 wrong guesses, and it carries the `Permission` -- read-only is the agent owner's choice. `API_VERSION` is checked by the hub before pairing. `ssh` holds `SshKey`, `SshTarget` (parses `ssh://user@host[:port]`, refusing anything that could reach `ssh` as an option) and `Tunnel` (see `fleet/`). `rotate::AgentKey` is the agent's key behind a swappable `ResolvesServerCert`: `begin` makes and saves `next-cert.pem`/`next-key.pem` (same answer if asked again, survives a restart), `commit(fp)` writes it over `cert.pem`/`key.pem` and serves it from the next handshake (a no-op for the key in use). API: `POST /api/v1/key` (`NextKey {fingerprint, other_hubs}`) and `POST /api/v1/key/commit` (`KeyChoice`), Full access only. `PinnedServer::pinned_any` accepts several pins. A hub's own key moves with `POST /api/v1/pair/key` (`KeyChoice`, any paired hub): `HubStore::announce` stores it as `TrustedHub.next`, and `HubStore::find` pins it in place of the old one the first time it's used. |
| `fleet/` | The hub's paired machines: `machines.toml` beside the config file (`MachineEntry {id, name, address, fingerprint, permission}`) plus a `RemoteMachine` for each, and the hub's `Identity`. `probe` (refuses another API version, this hub itself, or an address already added), `add` (pairs, then saves; the id is a slug of the name), `rename` (id unchanged) and `remove` (asks the agent to forget the hub, best effort, then drops it). `AppState.fleet`; pages in `handlers::machines` (`/machines`, `/machines/{add,pair,rename,remove}`), the two-step Add machine flow being address + code → `probe` → confirm page with the fingerprint → `add`. `sooth --link-add <name> <address> <code> <fingerprint>` does the same from a script. Copying the config folder moves the hub with its key and pairings. SSH links: an `address` of `ssh://user@host[:port]` (or bare `user@host`, see `link::ssh::is_ssh`) plus optional `agent_port` (default 8421) makes `connect` start a `link::ssh::Tunnel` -- a supervised `ssh -N -L 127.0.0.1:<local>:127.0.0.1:<agent_port>` with the hub's `link/ssh_ed25519` (`ssh_setup`, made by `ssh-keygen` on first need; `sooth --ssh-key` prints it), `BatchMode`, `ExitOnForwardFailure`, keepalives and `StrictHostKeyChecking=accept-new` against `link/known_hosts`, restarted with backoff (1 s to 30 s) on a local port fixed for its life -- and points the `RemoteMachine` at `https://127.0.0.1:<local>`, so mTLS pinning is unchanged. `probe`/`add` open a tunnel first (15 s to come up). A failed call on a down tunnel reports `SSH: <ssh's last stderr line>` (`Linked::reason`). `close_tunnels` kills every `ssh` synchronously; `main` calls it before re-exec, which would otherwise orphan them. The fleet test `a_machine_is_added_and_reached_through_an_ssh_tunnel` runs a throwaway `sshd` on loopback (skipped when there's none). In memory it keeps each machine's `Seen` (last `Reach`: `Online {facts, millis}` / `Offline {reason}`, and when it last answered) and the last unit listing per machine and kind set: `check`/`check_all` ask for facts within `REACH_TIMEOUT` (4 s), `listing` returns `Listing::{Live, Stale {as_of, reason}, Unreachable}`, `cached` reads the last listing without asking. A machine flipping online/offline, or one added, renamed or removed, sends `DashboardEvent::MachinesChanged` (SSE `machines-changed`; `notify_on` hands it the sender). `monitor::spawn` re-checks every machine every 30 s. `relay::spawn` follows each machine's agent event stream (`RemoteMachine::watch` on `GET /api/v1/events`, idle limit `WATCH_IDLE` 45 s, reopened with 1-30 s backoff) and re-broadcasts each `events::MachineChange` (`Status {service, status}` / `UnitsChanged`, plus the hub-only `Connected` when a stream (re)opens) as `DashboardEvent::Machine {id, change}`, SSE `machine-{id}`; it matches its streams to `Fleet::machines()` every `RECONCILE` (3 s), restarting one whose `MachineEntry` changed. The Activity feed records remote status changes with `Entry.machine` (the machine's name), taking each machine's baseline on `Connected`. The remote unit page redraws its status block from `GET /machines/{id}/units/{file}/live` on `sse:machine-{id}`. Pages: `web::scope::Scope` reads `?m=` (`All` / `Local` = `m=local` / `One(id)`, unknown id 404s). `handlers::services` draws a `Block` per machine in one table (`templates::services::machine_row` heads each when there's more than the hub's own; remote rows get `ListContext.on = Some(OnMachine {id, actions})`, which links them to `/machines/{id}/units/{file}`, drops SSE wiring and drag handles, offers Edit to `/machines/{id}/units/{file}/edit` only with `actions`, prefixes their `data-*` keys and bulk values with `{id}/`, and marks rows `data-remote` so `dragdrop.js` won't drop onto them); `/services/rows?m=` redraws on local events plus `Scope::refresh_on`'s machine triggers (`machines-changed`, `machine-units-changed` from remote actions, `sse:machine-{id}` per machine in scope, and every 120 s as a safety net; the Overview body and Ports' machines section use the same), and `/services/counts` counts remote units from `cached`. `handlers::remote_unit` serves the remote unit page and `POST /machines/{id}/units/{file}/{start,stop,restart}` (`?style=menu` answers a list menu), plus `GET`/`POST .../edit` (`templates::remote_unit::remote_edit_page`, raw text only; a 422 from the agent redisplays the submitted text), `POST .../move` and `POST .../delete` (to `/services?m={id}`), each refused for Read-only access or a version gap (`writable`); the page shows Edit/Delete and the group picker when `may_write` (Full, live, no gap). `handlers::raw_create` (every section's New page and `POST`) offers "Create on" once machines are paired (`raw_create::places`: this hub plus each machine, blocked for Read-only, not answering or a version gap; `templates::generic::{Place, place_on}`, checkboxes `place-<key>` with `local` for the hub, plus `places_shown`; `CreateForm.rest` is a `#[serde(flatten)]` map that catches them). `create` runs `create_here` (the old local path) and `create_there` (`remote_unit::writable` then `Machine::create_unit` with the raw text and env pairs) for each ticked place at once; only-the-hub keeps the old redirect/422 behaviour, all-ok redirects to the first unit page, and any failure redisplays the form with a per-machine message and only the failed places ticked. `POST /units/preflight` (no CSRF, read-only) answers `place_preflight` lines per ticked place: name free/taken (local `find_in_tree`, remote live listing), a Git Sync group here, or not answering. Pods (`handlers::pods`) still create on the hub only. The Services bulk bar is `handlers::bulk` (`templates::bulk`, `frontend/bulk.js`): `POST /services/bulk/plan` (no CSRF, read-only; `?steps=1` answers only `#bulk-plan-steps` when Move's folder or Copy's target changes) asks every machine involved once (`Side`: its units from `Fleet::listing` with status, `locked` from `writable`, `env_readable`, this hub's Git Sync folders) and the pure `bulk::plan` turns each `Pick` into a `Verdict::{Run, Skip}` plus warnings (a copy naming a `.pod`/`.network`/`.volume`/`.image`/`.build` the target lacks and that isn't copied along; env that can't be read); `POST /services/bulk` (`bulk::run`) works the plan out again and runs only its `Run` steps -- copies in dependency order (`copy_rank`) -- through `core::execute_action`/`core::move_unit`/`raw_create::create_here` here and `writable` + `Machine::{act, move_unit, create_unit}` there. A copy reads the source's env with `Machine::unit_env` (agent `GET /api/v1/units/{file}/env`, Full only, `api::UnitEnv {vars, reference}`) and drops the source's managed `EnvironmentFile=` line before the target adds its own. `POST /services/bulk/tags` runs `ImageTagsManager::check_image` for the ticked containers' pinned images, then sends `ImageTagsChanged`. `/machines/nav` is the sidebar's "Other machines" with dots, loaded by every page's shell. `Fleet::rotate_key(id)` asks for the next key, saves it as `fingerprint` with the old one in `MachineEntry.rotating_from` (both accepted, `Fleet::client`), then `finish_rotation` commits and drops the old pin; `check` calls `finish_rotation` while `rotating_from` is set, so a rotation cut short completes itself. `Facts.api_version` (0 from an agent too old to say) feeds `Fleet::version_gap(id)`: a reason when it isn't `API_VERSION`, which turns off actions on Services rows, the remote unit page and its POST, bulk, and key rotation. `/machines/status` is the sidebar's "N machines aren't answering" line; `frontend/connection.js` shows "Reconnecting to this hub…" (`body[data-hub-lost]`) between `htmx:sseError` and `htmx:sseOpen`. `POST /machines/rotate`. `Fleet::update_sooth(id)` (`POST /machines/update`, Full only, allowed despite a version gap; an agent without the route answers 404, shown as "too old to update from here") calls the agent's `POST /api/v1/update` (`api::Updater::Releases`: `selfupdate::update_once` with the agent's `[self_update]` repo, one at a time, then `restart` 500 ms after answering `UpdateDone {from, to}`, which `run_agent` turns into a `reexec` of the path captured at startup; `Updater::Fake` in tests, see `spawn_agent_updating_to`). `run_agent` also runs a `SelfUpdateManager` with the agent's own `[self_update]`, which `Updater::Releases` holds: `GET /api/v1/info` adds `Facts.update` (`selfupdate::UpdatePolicy {mode, available}`, from `SelfUpdateManager::policy`; `None` from the hub's own machine and old agents) and `PUT /api/v1/update` (Full, `api::UpdateModeChoice {mode}`) calls `SelfUpdateManager::set_mode`, which keeps the repo and interval. `Fleet::set_update_mode(id, mode)` (refused for Read-only, or for an agent whose facts carry no `update`) backs `POST /machines/update-policy` (`id` is a machine or `local` for this hub's own `AppState.self_update`); the Machines row draws `templates::machines::policy_form` (a select that submits on change) for Full access and `policy_text` otherwise, and the hub's own beside its version. Update everything is `POST /machines/update-all` (`handlers::machines::update_all`, one at a time): `Fleet::update_all` runs a fresh `check_all`, then `update_sooth` on every Full, answering machine at once (`fleet::AgentUpdate::{Updated, Current, Skipped, Failed}`); unless one `Failed` (`holding_back`) the hub then runs `selfupdate::update_once` with its own repo (`templates::machines::HubUpdate`). A hub that installed a new version answers `templates::settings::restarting_page_with("/machines", update_report(..))` and notifies `restart` 500 ms later (the session store is in memory, so a flash wouldn't survive); otherwise the report is the page's flash. The Machines row says when a machine's sooth is older than the hub's (`self_update::version::bump_is_greater`). `Fleet::rotate_hub_key` (`POST /machines/rotate-hub`) marks every machine `MachineEntry.old_hub_key` and saves that first, then writes the old key as `link/previous-{cert,key}.pem` and the new one over `cert.pem`/`key.pem` (a crash anywhere leaves each machine called with a key it trusts); `Fleet::client` uses the previous identity for marked machines. `tell_hub_key` announces the new key with the old one, unmarks, and calls once with the new one; `check` calls it for marked machines, and the previous key is deleted when none is left. Refused while any machine is still marked. `handlers::overview` and `handlers::ports` take `?m=` too (`ScopeQuery`; `Scope::choices(fleet, path)` builds the chips, `templates::scope::scope_switch` draws them): the Overview has a `MachineCard` per machine (remote facts from `Seen`, an `Answer::{Live, Stale, Unreachable}`), and secrets, newer tags and health checks still come from the hub's own machine only; Ports draws each remote machine's `PublishPort=` mappings from its listing (`templates::ports::remote_ports`, `/ports/machines?m=`), conflicts per machine, port links on `MachineEntry::host()` via `data-host`. |
| `web/handlers/compare.rs` | Comparing across machines; reads only. `GET /compare/{file}?a=&b=` (`a`/`b`: `local` or a machine id, defaulting to this hub and the first machine) loads the file on each side (this hub from disk, a machine from `Fleet::listing` with Services' kinds -- a listing carries every unit there) and renders the pure `diff` (a line LCS, `DiffRow {left, right}`, changed runs paired row by row, gives up aligning past `MAX_CELLS`) through `templates::compare`. `compare_link` (the unit pages' *Compare…*, via `DetailCtx.compare` and `RemoteUnitPage.compare`) points at the first other place that has the file, from `Fleet::cached`. Image drift: the pure `drift` over `Side {key, name, all}` resolves each container's image with `refs::container_image` and keeps the file names with more than one distinct image (`Drift {holdings}`; `other_than`, `describe`). `fleet_drift` builds the sides from this hub's units plus each machine's last cached listing, never asking over the network; Services passes it as `ListContext.drift` (the row's "image differs" badge, `templates::list::drift_badge`, linking to the compare page) and the Overview lists it as `Overview.image_drift` under Needs you, limited to drift touching a machine in scope. |
| `activity.rs` | The Overview's Activity feed. `ActivityLog` keeps the last 500 `Entry`s in memory and in `activity.jsonl` beside the config file (appended per entry, compacted when the file reaches twice that). `spawn` derives entries from the event channel -- a unit's settled state changing (failed / recovered / started / stopped; the startup baseline comes from one status load, so a restart doesn't flood the feed) and a git sync's commit changing or erroring -- and sends `DashboardEvent::ActivityChanged`, which `/overview/activity` refreshes on. |
| `containerhealth.rs` | Podman `HealthCmd=` results for the status cell: one `podman ps` per list render, only when a listed container declares a check, parsed from the `(healthy)` suffix; containers are matched by `ContainerName=` or quadlet's default `systemd-<stem>`. Not pushed over SSE -- it's as fresh as the last `/rows` render. |
| `journal.rs` | Shells out to `journalctl --user -u <service> -o json` for the log tail + live follow, parsed into `LogLine`s (`parse_json_line`) that carry each entry's systemd invocation ID (`_SYSTEMD_INVOCATION_ID`, or `USER_INVOCATION_ID` for the manager's own Starting/Stopped messages). `templates::logs` groups lines into runs by it: earlier runs get `.log-old` + a divider, and the "Latest run only" toggle (default on) hides them via CSS; `frontend/logs.js` applies the same marking to live lines. Live lines are `log_line` HTML fragments over SSE, passed through `handlers::logs::normalize_newlines` (`\r`/`\r\n` → `\n`, as the HTML parser does to the initial page) so live and reloaded lines render alike. (`quadlet::gitsync::git` is the app's other shell-out, to `git`.) |
| `imageinfo.rs` | `podman image inspect` for an image's `EXPOSE` ports, and `podman pull` (another shell-out). Inspect is best-effort: any failure (image not pulled, podman missing, timeout) is `None`. A pod member whose image couldn't be inspected (and isn't a `.build`) gets a "Pull image" button: `POST /ports/pull` takes the member's `file_name` (the image is resolved from its quadlet, never from the request), pulls, and answers with the re-rendered `<tbody>` -- a failed pull is a 200 with podman's message inline under that member, since htmx drops non-2xx bodies. Used by the Ports screen and the Services list, both through `core::member_exposure` (each member's `ExposeHostPort=` + its image's `EXPOSE`, image resolved through `.image`/`.build` quadlets by `refs::container_image`, each distinct image inspected once): the Ports screen shows a pod-published port against the pod member(s) that serve its container port (`quadlet::ports::serves`), else against the pod itself when none declares it, unless the port is assigned by hand (the row's assign control, `POST /ports/assign` → `core::assign_pod_port`: exclusive across the pod's members, a `portnotes` write -- no reload, no restart, since podman never sees it), which wins over both. The Ports screen's "Host network" table records a `Network=host` container's ports (`POST /ports/host` → `core::set_host_port`, likewise a `portnotes` write only; it answers with the whole `templates::ports::ports_content`, so a first port brings the ports table in with it, and a bad port comes back as a 200 with an error banner). Each match carries a `ports::Why` (assigned / `ExposeHostPort=` / image `EXPOSE`), rendered by `templates::port_why` as the tooltip on the Ports screen's target and on the Services list's split pills. A pod member's detail page shows that same share as its Ports fact (`core::member_pod_ports` → `templates::member_ports_summary`, refreshed via `/ports?split=1&member=1`), since a member can't publish ports of its own; the Services list's Ports column moves each such port onto the serving member's row and leaves only the unserved ones on the pod (`core::split_pod_ports` → `ports::split_pod_ports`, `ListContext.ports`, refreshed via the per-unit `/ports?split=1`). A pod's detail page still lists all of its own ports. Also the row kebab's image update check (`check_update`): the local image's `RepoDigests`/`Id` against the registry's current manifest via `podman manifest inspect` (an index matches if any per-platform digest is one the local image was pulled as; a single manifest by config digest == local `Id`), a short name asked about as the local tag it resolved to, digest-pinned and `localhost/` images refused. `GET {unit}/image-update` checks (no CSRF, nothing pulled), `POST` pulls then restarts the unit if running *or failed*; both answer with the re-rendered `.menu-update` slot (`templates::image_update_slot`), a failed pull as a 200 with podman's message. The image always comes from the quadlet (`core::pullable_image`, shared with `/ports/pull`). Also `list_tags` (`podman search --list-tags`, a short name qualified through its local tag like `check_update`) for `imagetags`. |
| `web/routes.rs` | Router assembly. `mount_unit_routes` registers the shared per-unit routes (detail/actions/start/…/image-update/image-tag/edit/delete/**move**/logs) at **six** prefixes: `/containers /pods /volumes /networks /images /units`. Plus the group-directory routes (`handlers::groups` → `core::*group*`): `POST /groups` (`mkdir` an empty group, or a subgroup with a `parent` field), `/groups/move` (re-parent), `/groups/rename` (rename the leaf), `/groups/delete` (rmdir — refused while any unit lives under it). And the Git Sync routes (`handlers::gitsync` → `GitSyncManager`): `GET /git-sync` (page) + `POST` (add), `/git-sync/rows` (status fragment), `/git-sync/branches` (the add/Edit forms' branch picker: `git ls-remote` of the posted `remote`, CSRF-checked since it contacts that URL, a failed listing answered as a 200 text-box fallback), `/git-sync/{sync,force,delete}` — each takes its target `group` from the POST body, not a `{group}` path segment, since a nested group's `/` can't live in one. The self-update routes (`handlers::selfupdate` → `SelfUpdateManager`) live under `/settings/self-update` instead of a dedicated page (there's exactly one target, unlike git-sync's arbitrary-many groups): `GET`/`POST` (card fragment + save), `/self-update/check`, `/self-update/download`. Installing a downloaded update posts to the existing `/settings/restart`, not a self-update-specific route. The pinned-tag card's `GET /settings/image-tags` (status fragment) and `POST /settings/image-tags/check` (`handlers::imagetags`) sit beside them; its settings save with the main form. The Secrets routes (`handlers::secrets`): `GET`/`POST /secrets` (page + set/replace, optional `restart`), `/secrets/delete`, `/secrets/restart`, `/secrets/reveal` (plain-text value, `no-store`), and `GET /secrets/chips` (editor insert-panel fragment) -- each takes the secret `name` from the POST body. The Registries routes (`handlers::registries`): `GET`/`POST /registries` (page + log in; a row's Update is a GET form prefilling `?registry=&username=`) `/registries/logout` and `/registries/permanent`, which take the `registry` (and an optional `place`, a machine id) from the POST body. |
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
  runner builds that target directly), shipping the raw `sooth` binary per
  target -- no archive, since `self_update` (see `crate::selfupdate`)
  matches an asset by the target triple as a substring of its name.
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
