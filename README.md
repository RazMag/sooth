# sooth

A web dashboard for managing rootless [Podman Quadlets][quadlet] — no
database, no separate agent, no state of its own. The quadlet directory on
disk *is* the state; systemd's D-Bus API is used directly for
start/stop/enable/disable and live status. sooth is a single binary with its
CSS/JS embedded, so it runs from any directory.

[quadlet]: https://docs.podman.io/en/latest/markdown/podman-systemd.unit.5.html

## Scope

- **Rootless only.** It manages `$XDG_CONFIG_HOME/containers/systemd` (usually
  `~/.config/containers/systemd`) and talks to `systemctl --user`'s D-Bus
  session — not the system-wide quadlet locations.
- Template units (`name@.container`) are listed read-only; instantiate them
  with the CLI.
- Subdirectories of the quadlet directory *are* descended into (they're the
  "groups" a unit can be filed under); `.d/` drop-in directories are not, and
  are not merged into what's shown.

## Features

- **Overview** home page — how many services are up, tiles for running,
  failed, newer image tags and Git Sync, this machine's card, and a "Needs
  you" list of problems with the action that fixes each, plus an Activity
  feed of units failing, recovering, starting and stopping and Git Sync
  updates (kept in `activity.jsonl` beside the config file).
- **Services** page — Containers and Pods combined, with a
  total/running/failed stat bar and an All / Running / Stopped / Failed
  filter, Boot and Auto-update columns, a health-check verdict for
  containers with a `HealthCmd=`, and a bulk bar to restart, start,
  stop, move to a folder, copy to another machine or check for newer tags
  on ticked rows from any machine; every change shows a plan first, with
  what will be skipped and why. Unit pages have Overview, Config and Logs tabs. A pod's
  published ports show on the member
  container that serves them (the one you assigned it to on the Ports
  screen, else by its `ExposeHostPort=` or its image's `EXPOSE`); only ports
  none of them serve stay on the pod row.
- A **Machine** page with this host's facts, health checks and tool
  versions, whose tabs are the **Volumes**, **Networks**, and **Images**
  (Image + Build units) lists, plus a generic `/units` listing that covers
  every kind and is the only home for `.kube` units.
- **Images & tags** — every container pinned to a version tag that has a
  newer one, with a Switch menu.
- **New unit templates** — the New pages offer starter quadlets to open
  the editor with.
- **Ports** — every declared `PublishPort=` across Containers and Pods, with
  a card up top for each host port claimed twice (who holds it, who would
  fail to bind). A pod's port can be assigned to the member
  container behind it (hover a port's container to see why it's matched
  where it is). A pod member's detail page lists the pod ports that reach
  it. A `Network=host` container has no `PublishPort=` to read, so the
  screen's "Host network" table lets you record the ports it listens on;
  they then show here, on the Services list and on its detail page, and are
  checked for conflicts like any published port. Both are saved by sooth in
  `.sooth/port-notes.toml` in the quadlet directory, not in the quadlet
  files, so they only change what sooth displays, and a git sync never
  overwrites them.
- **Pods, Directories and Flat layouts** — every list table can switch
  between three layouts (remembered per browser). Flat is one name-sorted
  list with chips for each unit's pod and folder.
  - **Pods** nests a pod's units under its row: its member containers
    (`Pod=`), plus any volume, network, image, or build used only by that
    pod. A resource several pods share appears as a linked leaf under each
    of them, and everything else sits under "Standalone". Each pod
    collapses on its own.
  - **Directories** shows your group folders, with drag-and-drop filing.
- **Secrets & env** — Secrets, Registries and Host variables as one page
  with three tabs. Host variables are the `${NAME}` variables a quadlet file can
  interpolate. sooth manages its own set through an `environment.d` drop-in
  (`~/.config/environment.d/50-sooth.conf`) and also pushes each change to
  the running user manager over D-Bus, so it applies without a re-login.
  Variables from other `environment.d` files are shown read-only. With
  other machines paired, an "On each machine" grid shows each variable's
  value on every machine, whether it's the same everywhere or has N
  different values, and where a unit needs one that isn't set. Only names
  set or used somewhere leave a machine, never the rest of its
  environment. The add form's "Set on" sets it on the machines you tick
  (only ones that are answering), and each cell can remove it there.
- **Compare across machines** — with other machines paired, a unit page's
  *Compare…* shows the same quadlet file from two machines side by side,
  with the lines that differ marked. A container whose image differs
  between machines (version drift, such as `app:1.2` here and `app:1.3`
  there) is flagged "image differs" on Services and listed under Needs you
  on the Overview.
- **Live status** over Server-Sent Events: status badges, stat counts, and
  action buttons update within about a second of a real systemd state change,
  no page refresh. Externally-edited quadlet files are picked up the same way.
- **Lifecycle actions** — start, stop, restart, enable, disable — issued
  straight over systemd's D-Bus manager interface.
- **Create / edit** for every kind is a raw INI editor (CodeMirror,
  syntax-highlighted, live-validated against the exact check the write path
  runs). The file-name field takes a bare stem; the extension comes from the
  section (`/units/new` has a kind picker). A collapsible panel lists the
  host `${NAME}` variables for one-click insertion.
- `.container` / `.build` create and edit also carry a Name/Value environment
  editor: sooth writes the variables to a sidecar
  `<quadlet_dir>/env/<name>.env` and keeps a managed `EnvironmentFile=` line
  pointing at it (added when there are variables, removed when there are
  none; any other `EnvironmentFile=` lines are left alone).
- **Groups** — file quadlets into subdirectories of the quadlet directory
  (`media/`, `infra/db/`, …) from the UI: an optional field on the New form,
  and a "Move" control on every unit's detail page and row menu. Podman
  recurses into these subdirectories and the name has no effect on the
  generated unit, so a move is a plain file rename — the service keeps running.
  The list tables group by directory into collapsible sections (root units
  first, then one section per group; collapsed state is remembered per
  browser). `.d/` drop-in directories and the `env/` sidecar dir are still
  skipped.
- **Git Sync** — point a group directory at a git repository from the Git
  Sync page and sooth keeps it up to date on its own: it checks the remote
  on a per-sync interval, and fast-forwards the local checkout whenever it
  moves (adding/removing a sync applies immediately, no restart). The
  branch it tracks is picked from the remote's own branches (listed once
  you enter the remote, or open a sync's Edit dialog) and can be switched
  later; leave it on "Remote default" to follow the remote's `HEAD`. Auth is
  whatever already works for this user's own `git` — SSH agent,
  `~/.ssh/config`, a credential helper — sooth stores no credentials of its
  own. A checkout that has diverged from the remote is reported as an error
  rather than silently overwritten; a "Force resync" action is there to
  discard the divergence on purpose. When an update changes a container,
  pod or kube unit (or one of its `.d/` drop-ins), sooth restarts it so the
  new configuration takes effect — only if it was running or failed; a
  stopped unit stays stopped. A newly added one (including everything in a
  freshly added sync) is started if it would be running after a reboot
  anyway: its `[Install]` section enables it, or it joins a pod that's
  running. One deleted from the repo is stopped before its file goes away,
  so its container is cleaned up too. Changing a pod restarts its member
  containers as well — podman can only apply pod-level settings such as
  `PublishPort=` by recreating the pod. Volumes and networks are left as
  they are, data included. Files inside a synced group are managed
  by the remote and get overwritten on the next sync, so don't hand-edit them.
- **Secrets** — a page over this user's podman secret store
  (`podman secret`): add, replace, and delete secrets, see which units use
  each one, and set any that a quadlet references via `Secret=` but that
  don't exist yet. Replacing a secret can restart the units using it in the
  same step (running and failed ones; stopped units stay stopped), or later
  with the row's restart icon. Values are piped to podman on stdin and never
  logged; a value is only displayed when you click its eye icon (click again
  to hide; a copy button shows while it's visible), and that response is
  marked uncacheable. A container's detail page flags missing secrets, the
  editor's insert panel can add a `Secret=` line, and deleting a secret is
  refused while any quadlet still references it. With other machines
  paired, an "On each machine" grid shows each secret as set, missing
  (a unit there needs it), not needed or unknown on every machine (names
  only, never values), and Add or *Set on…* stores a value on the machines
  you tick. A machine that isn't answering gets it once it does: the hub
  keeps the queued value in `secret-queue.json` beside its config file,
  readable by you only. See
  [Secrets and Git Sync](#secrets-and-git-sync).
- **Registries** — log in to the container registries your private images
  come from. sooth runs `podman login` and saves the login to
  `~/.config/containers/auth.json`, where podman finds it for every unit,
  including after a reboot. A plain `podman login` from a shell saves to
  `$XDG_RUNTIME_DIR` instead, which is cleared at reboot. The page lists
  each registry with its username, never the password, and flags
  session-only logins as "Until reboot". Logging in to a registry again
  replaces its credentials (and removes a session-only login for it that
  would otherwise take precedence), and Remove logs out of it. The password
  is piped to podman on stdin and never logged or shown again. Prefer a
  read-only access token: podman stores it unencrypted (owner-only).
  *Make permanent* saves a session-only login as it is, without the
  password. With other machines paired, an "On each machine" grid shows
  each login as saved, until reboot or missing on every machine, with Make
  permanent and log out per machine, and the login form's "Log in on"
  logs in on the machines you tick (only ones that are answering: a
  password is never queued).
- **Self-update** — checks GitHub Releases for a newer `sooth` binary on a
  schedule, from the Updates card on the Settings page: *Off* (the default),
  *Notify* (surface an "update available" banner, then let a human download
  it and separately install it when ready), or *Auto* (download and install
  without asking). Installing always restarts sooth (same as the Restart
  button: in-memory sessions are cleared and the dashboard is briefly
  unavailable). Point it at a fork's own repo via the Updates card's "GitHub
  repository" field if it publishes its own releases.
- **Newer tags for pinned containers** — a container whose image names a
  version tag (`nginx:1.25.3`, `postgres:16.4-alpine3.20`,
  `ghcr.io/home-assistant/home-assistant:2026.9.3`) rather than `latest`
  gets a badge on its list row naming the newest tag of the same kind once
  the registry has one. The badge opens a menu with the newest patch, the
  newest in the same major version, and the newest overall, and each one has
  a **Switch** button. Switching pulls the new image first, then rewrites the
  tag in `Image=` (in the container's own file, or in its `.image` quadlet,
  which moves every container using it), reloads, and restarts the
  container if it was running or failed. Only tags with the same shape are
  compared (the same `v` prefix, the same number of parts, the same suffix
  such as `-alpine`), and prereleases (`-rc1`, `2026.11.0b3`, `.dev…`) are
  never offered. Registries are checked in the background once a day by
  default; the interval, an on/off switch and a "Check now" button are on
  the Settings page's Updates section, and a row's "Check for update" also
  re-checks. Switching is refused for a container in a git-synced group,
  since the next sync would put the old tag back.
- Writes are atomic (temp file + `rename`) and validated up front — including
  a best-effort dry-run against the real podman quadlet generator — so a
  reader never sees a partial file and an invalid submission never lands.
- **Log viewer** with a live tail (`journalctl --user -u <unit>`).
- Single-operator **auth**: one argon2-hashed password, `HttpOnly` +
  `SameSite=Strict` session cookie, CSRF tokens on every mutating form.
  Sessions are in-memory, so restarting the process signs everyone out.
- Light / dark theme with no flash on reload; the sidebar collapses to a
  drawer on narrow viewports.

## Secrets and Git Sync

Keep secret *values* out of quadlet files — and out of any repo you
git-sync — by putting only secret *names* there:

```ini
[Container]
Image=docker.io/library/postgres:17
Secret=db-password,type=env,target=POSTGRES_PASSWORD
# or as a file at /run/secrets/tls-key:
Secret=tls-key,type=mount
```

Then set `db-password` once on the host from the Secrets page. A synced
group whose units reference secrets that aren't set yet shows a
"N missing" badge on its Git Sync card linking straight to them; the sync
itself still runs, and the affected units just fail to start until the
secret exists. Avoid `Environment=`, the per-container env editor, and
host `${NAME}` variables for sensitive values — all three are plain text on
disk (and host variables are visible to every user service).

A container reads its secrets at start, so a replaced value only takes
effect once the units using it restart — leave "Restart … using it" ticked
when replacing, or use the row's restart icon. Podman's default `file`
driver stores values unencrypted, readable only by this user, under
`~/.local/share/containers/storage/secrets`; for encryption at rest,
configure podman's `pass` or `shell` driver in `containers.conf` — sooth
works the same with any driver.

## Install

### Quick install

```sh
curl -fsSL https://raw.githubusercontent.com/RazMag/sooth/main/install.sh | sh
```

Downloads the latest release binary for your architecture, installs it to
`~/.local/bin`, generates a password hash (prompted once, hidden input), and
sets it up as a `systemd --user` service (`~/.config/systemd/user/sooth.service`,
enabled and started) with its config in `~/.config/sooth/sooth.env`. Re-run
the same command anytime to update — it re-downloads the binary, rewrites the
unit, and restarts the service, keeping the existing password hash unless
`--reset-password` is given.

Flags (or matching env vars, for piped invocations that would rather not deal
with `sh -s --`): `--repo <owner/name>` to install from a fork's own
releases, `--version <tag>` to pin a release, `--install-dir <dir>`,
`--hash <argon2-hash>` / `--reset-password`, `--bind-addr <addr:port>`,
`--no-start` to install without enabling/starting the service, and
`--uninstall [--purge]` to remove everything it installed. See
`install.sh --help` for the full list. Requires curl or wget, `sha256sum`
(or `shasum`/`openssl`) to verify the download, and a working
`systemctl --user` session (enable lingering, or run it from an active login
session) — see [Requirements](#requirements) below for what sooth itself
needs at runtime.

To build from source instead — for local development, a platform without a
prebuilt release, or `just`-driven workflows — see
[Build from source](#build-from-source).

### Requirements

- **Linux with systemd**, used as a normal (non-root) user with a working
  user session bus — `systemctl --user` must function (enable lingering, or
  run it from an active login session).
- **Podman with Quadlet support** (4.4+). The podman quadlet generator
  (`/usr/lib/systemd/user-generators/podman-user-generator`) is used for
  dry-run validation when present; sooth still works without it, relying on
  its own structural checks.
- **`git` on `PATH`** only if you use Git Sync — sooth shells out to it
  (clone/fetch/reset), running as this same user, so whatever `git` setup
  already works for that user (SSH agent, credential helper, …) is what
  Git Sync gets too.
- **Outbound HTTPS to your image registries** for the pinned-tag check,
  which is on by default: `podman search --list-tags` for each repository a
  container is pinned to. It can be turned off on the Settings page.
- **Outbound HTTPS to GitHub** only if you enable self-update — it checks
  `api.github.com` and downloads from GitHub's release CDN, matching only an
  asset built for the exact host architecture (`x86_64`/`aarch64`
  `linux-gnu`).
- **A Rust stable toolchain**, 2024 edition (rustc 1.85 or newer), to build.
  `rust-toolchain.toml` pins `stable` with `rustfmt`/`clippy`; `rustup` picks
  it up automatically, no manual `rustup default` needed.
- **Node.js 22+** only if you want to rebuild the frontend assets —
  `static/style.css` and `static/app.js` are committed, and `cargo build`
  falls back to them when no Node toolchain is present.
- **[`just`](https://github.com/casey/just)** is optional — a `justfile` at
  the repo root wraps the commands below for local development. See
  [Development](#development).

### Build from source

```sh
cargo build --release

# One-time: generate a password hash (prompts twice, hidden input)
./target/release/sooth --hash-password

# Then run the server
SOOTH_AUTH_PASSWORD_HASH='<hash from above>' ./target/release/sooth
```

By default it binds `127.0.0.1:8420`.

### Configuration

Layered, later wins: built-in defaults → an optional TOML file →
`SOOTH_`-prefixed environment variables. The TOML file defaults to
`~/.config/sooth/config.toml`, overridable with `SOOTH_CONFIG`. Env vars
winning last suits deploying sooth itself as a systemd user service with
secrets in an `EnvironmentFile=`.

| Variable | Default | Purpose |
|---|---|---|
| `SOOTH_AUTH_PASSWORD_HASH` | *(required)* | An argon2 PHC hash from `--hash-password`. Startup fails fast if missing or invalid. |
| `SOOTH_BIND_ADDR` | `127.0.0.1:8420` | Listen address. |
| `SOOTH_QUADLET_DIR` | *(auto-detected)* | Override the quadlet directory (mainly for testing). |
| `SOOTH_COOKIE_SECURE` | `false` | Require HTTPS for the session cookie. Set `true` when reachable off-box, behind a TLS-terminating reverse proxy. |
| `SOOTH_LOG_FILTER` | `sooth=info,tower_http=info,zbus=warn` | A `tracing-subscriber` `EnvFilter` string; `RUST_LOG` also works. |
| `SOOTH_SESSION_IDLE_TIMEOUT_SECS` | `43200` (12h) | Session idle expiry. |
| `SOOTH_AGENT_BIND_ADDR` | `127.0.0.1:8421` | Agent mode only: where the machine API listens (HTTPS, mutual TLS). |

All of these are also editable from the in-app Settings page, which writes
back to the resolved TOML file; changes there take effect on the next
restart. The Settings page can also set a new login password (it verifies
the current one, then writes the new hash to the same file). A field pinned
by a `SOOTH_*` variable is shown read-only there, since the environment
layer would override the saved value on the next start anyway. A **Restart**
button on the same page winds the server down and re-execs the binary in
place (same argv and environment) so those saved changes take effect without
shell access — it doesn't rely on a systemd `Restart=` or a known unit name.

### Machines and agents (v2 work in progress)

The dashboard you log in to is the **hub**. Another machine joins it by
running sooth as an **agent**, which serves only that machine's API: no web
UI and no password.

1. On the new machine, run `sooth --agent` (as a user service, like the
   dashboard). On its first start it makes a key and prints a pairing code
   and the key's fingerprint. `sooth --pair-code` makes a fresh code at any
   time; add `--read-only` to let the hub look at the machine but not act on
   it. A code works once, for 10 minutes.
2. In the hub, open **Machines → Add machine**, enter the agent's address
   (`https://host:8421`) and the code, and check that the fingerprint shown
   matches the one the machine printed. Name it, and it's paired.

Once paired, the machine shows up in the sidebar with a dot (green when
it answers, a hollow red ring when it doesn't; the hub checks every 30
seconds). Each machine streams its changes to the hub, so pages showing it
update as soon as a unit there starts, stops, fails or changes, and the
Overview's Activity feed lists them under the machine's name. **Services** lists every machine's containers and pods in one
table, a header row per machine; the chips above it, or `?m=<machine>` in
the address (`?m=local` for the hub's own), narrow it to one. Another
machine's unit page shows its status, its quadlet and the end of its
journal, with Start, Stop and Restart, Edit, a group picker and Delete
when the hub has full access (a unit's environment variables there can't
be edited from the hub yet). A
machine that stops answering keeps showing what it last reported, marked
offline, with its actions turned off and a Retry. The **Overview** has a
card per machine and counts them all, and **Ports** lists each machine's
published ports under its own heading; both take the same chips and
`?m=`.

**Over SSH.** For a machine the hub can reach over SSH but not on the
agent's port, leave the agent on its default `127.0.0.1:8421` and enter
`ssh://user@host` (or `ssh://user@host:2222`) as the address. First add
the hub's SSH key, shown under *Adding over SSH* on the Machines page (or
printed by `sooth --ssh-key`), to that user's `~/.ssh/authorized_keys`.
The hub keeps an `ssh -N -L` tunnel open to the agent, reconnecting with
backoff when it drops, and talks to the agent through it with the same
pinned keys. It uses your `~/.ssh/config`, so host aliases and jump hosts
work; the SSH host key is trusted on first use and kept in `link/known_hosts`.

Hub and agent talk over HTTPS with mutual TLS, and each accepts only the
key it pinned at pairing: there's no certificate authority and no password
on the wire. The agent listens on `127.0.0.1:8421` by default; set
`SOOTH_AGENT_BIND_ADDR` (e.g. `0.0.0.0:8421`) for a hub on another machine
to reach it. Unpairing from the Machines page also makes the agent forget
the hub.

**Versions.** Each machine reports the agent API version its sooth
speaks. One on another version than the hub (an older sooth there, or an
older hub) is shown read-only, with which side to update; Machines lists
each machine's sooth version, link, latency and key, and the sidebar
says which machines aren't answering.

**Creating units on other machines.** With machines paired, the New unit
form has a *Create on* row: tick this hub, any machine the hub has full
access to, or several at once. Below it, each ticked machine says whether
it's ready or already has a unit of that name. Every machine checks the
file itself when you press Create; if some refuse it, the form comes back
saying where it was created and why it wasn't elsewhere. New pods are
still created on the hub only.

**Updating sooth on a machine.** The update button on a machine's row
(with Full access, while it answers) has its agent install the latest sooth
release from GitHub, the same one *Settings → Updates* would pick (the
repository is the agent's own `[self_update]` `repo`), and restart into
it. Its services keep running; the machine drops off for a few seconds and
comes back on the new version. A machine older than the hub says so under
its version, and one whose agent API no longer matches the hub's can still
be updated this way. An agent's own `[self_update]` mode (`notify` or
`auto`) works as on a hub, with no dashboard of its own to click through.
Each machine's row shows that mode beside its version as *Updates:
Off / Notify / Auto*, with the newer release its last check found, and the
hub's own setting sits beside the hub's version at the top. With Full
access you change it right there; the agent saves it in its
`[self_update]` and applies it at once. Agents too old to report it show
nothing there.

**Update everything** (at the top of the Machines page) updates every
machine the hub has Full access to and that answers, all at once, and
then the hub itself. The hub goes last because a hub newer than an agent
may no longer manage it, so if any machine fails to update the hub stays
on its version and the report says which machine held it back. Machines
the hub may only look at, or that aren't answering, are left alone and
listed with the reason. When the hub installs a new version it restarts
into it, and you sign in again once it's back.

**Rotating a machine's key.** The key button on a machine's row (with Full
access) has its agent make a new key and switch to it, without a restart.
The hub saves the new key before asking the agent to switch and accepts
either one meanwhile, so a connection dropped halfway is finished at the
next check rather than leaving the machine unreachable. Any other hub
paired with that machine pinned the old key, so it has to pair again; the
notice after rotating names them.

**Rotating this hub's key.** *Rotate key* next to the hub's own key on the
Machines page gives the hub a new key and tells each machine, calling with
the old key one last time; the machine trusts the new key from then on and
drops the old one the first time the hub calls with it. A machine that's
offline keeps being called with the old key, and is told when it next
answers. The old key is kept as `link/previous-*.pem` until every machine
has been told, then deleted.

**Where this lives.** Each sooth keeps its key in `link/` beside its config
file (`~/.config/sooth/link/`: `cert.pem`, and `key.pem` readable only by
you). The hub's paired machines are in `~/.config/sooth/machines.toml`; an
agent's paired hubs are in its `link/hubs.toml`. **To move the hub** to
another machine, stop it, copy the whole `~/.config/sooth/` folder over,
and start sooth there: it keeps its key, so every agent still recognises it.
Keep that folder private, since the keys in it (including the hub's SSH key,
`link/ssh_ed25519`) are what the agents trust.

To try it on one machine, `just dev-fleet` runs a dashboard on 8420 and an
agent on 8421 against one scratch directory and pairs them as "Dev agent",
so Services lists every unit twice: once on the hub, and once read through
the agent. The agent's requests show in the output, prefixed `[agent]`.
`just dev-fleet --ssh` pairs it as an SSH link instead: it starts a
throwaway `sshd` on 8422 (bound to 127.0.0.1, running as you, letting in
only the dashboard's SSH key) and pairs "Dev agent (SSH)" at
`ssh://you@127.0.0.1:8422`, so every call goes through the dashboard's SSH
tunnel. It needs OpenSSH's server installed and leaves your real `~/.ssh`
and system sshd alone.

### Run as a systemd user service

The [quick install](#quick-install) script sets this up for you automatically
against the release binary. For a binary built from source, wire it up
manually:

```ini
# ~/.config/systemd/user/sooth.service
[Unit]
Description=sooth dashboard

[Service]
EnvironmentFile=%h/.config/sooth/sooth.env
ExecStart=%h/path/to/sooth/target/release/sooth

[Install]
WantedBy=default.target
```

`sooth.env` holds `SOOTH_AUTH_PASSWORD_HASH=...` and any other overrides.
Logs go to the user journal automatically (`journalctl --user -u sooth`),
since systemd captures unit stdout by default.

## Development

`static/style.css` and `static/app.js` are committed build artifacts
(Tailwind v4 + esbuild + CodeMirror 6, from `frontend/**`). `cargo build`
embeds them via `rust-embed`, so a build with no Node toolchain still
produces a working binary from whatever is checked in.

When Node *is* set up, `build.rs` re-runs the frontend build on
`cargo build` / `cargo run`, but only when something under `frontend/**` (or
`package.json` / the build script) changed since the last build.

### Using `just`

A [`justfile`](justfile) at the repo root wraps the raw `cargo`/`npm`
commands below into one command surface. It's a thin convenience layer, not
a replacement — everything it runs is one of the commands documented in this
section, and `cargo`/`npm`/`scripts/run-dev.sh` still work directly with no
`just` installed. Run `just` or `just --list` to see the recipes:

| Recipe | Does |
|---|---|
| `just build` / `just release` | `cargo build` / `cargo build --release` |
| `just run` | `cargo run` — build (if needed) and serve, using real config/env discovery |
| `just test` | `cargo test` |
| `just fmt` / `just fmt-check` | `cargo fmt` / `cargo fmt --check` |
| `just lint` | `cargo clippy --all-targets -- -D warnings` |
| `just check` | `fmt-check` + `lint` + `test`, no frontend rebuild |
| `just frontend` | `npm ci && npm run build` |
| `just watch-frontend` | `npm run watch` |
| `just dev [args...]` | `scripts/run-dev.sh [args...]` (args are forwarded) |
| `just dev-fleet [args...]` | `scripts/run-dev.sh --with-agent [args...]`: also runs `sooth --agent` on the next port and has the dashboard read units through it |
| `just ci` | reproduces `.github/workflows/ci.yml` locally, end to end |

`just dev` forwards arguments as-is, e.g. `just dev --port 8123
--fake-no-podman` is `scripts/run-dev.sh --port 8123 --fake-no-podman`.

### Commands

```sh
npm ci            # once, to enable frontend rebuilds
cargo run         # rebuilds static/ from frontend/** if needed, then serves

cargo test        # parser / naming / writer / ports / envfile unit tests
cargo clippy --all-targets
cargo fmt --check
```

Iterating on the UI: run `npm run watch` (or `just watch-frontend`) in a
second pane — it rewrites `static/` on save and a debug build re-reads it
per request, so you don't restart the server. Without watch, restart
`cargo run` to pick up a `frontend/**` edit. `SOOTH_SKIP_FRONTEND_BUILD=1`
skips the frontend build entirely (e.g. a read-only checkout).

`scripts/run-dev.sh` (or `just dev`) builds and runs sooth against a
throwaway scratch quadlet directory (seeded with a demo container, a
demo pod -- two containers, a network and a volume -- and a few containers
pinned to old version tags, which get newer-tag badges once the startup
check has listed their registries) instead of
your real `~/.config/containers/systemd`, so you can poke at the dashboard
without touching anything real:

```sh
scripts/run-dev.sh                 # prompts for a password, fresh scratch dir
scripts/run-dev.sh --port 8123 --dir /tmp/sooth-scratch --no-seed
```

It also skips your real `~/.config/sooth/config.toml`. Each scratch dir gets
its own empty config at `.sooth-dev/config.toml`, so a self-update or git sync
you configured for real use can't swap the release binary over your build or
clone into the scratch dir. Pass `--config <path>` to use a specific config
instead.

`--fake-no-podman` and `--fake-linger-disabled` exercise the Settings "System"
card and the dashboard warning banner (see `src/health.rs`) by running sooth
inside a `bwrap` sandbox that hides just the relevant path -- your real
system is never touched:

```sh
scripts/run-dev.sh --fake-no-podman --fake-linger-disabled
```

CI (`.github/workflows/ci.yml`) runs two jobs: `frontend` rebuilds the
assets and fails if `static/` is stale (`git diff --exit-code`), and `rust`
runs `cargo fmt --check`, `cargo clippy --all-targets -D warnings`, and
`cargo test` with `SOOTH_SKIP_FRONTEND_BUILD=1`. `just ci` runs the same
sequence locally (see the table above).

### Manual smoke test

1. `sooth --hash-password`, set `SOOTH_AUTH_PASSWORD_HASH`, run it, log in.
2. Confirm Services shows correct total/running/failed counts and each
   sidebar section lists what's already in the quadlet directory.
3. Create a container from the Services "+ Container" editor; confirm live
   validation (`✓ / ✗`), that it lands on disk with the INI you typed, and
   `systemctl --user list-unit-files` shows the generated `.service`.
4. Start it from the kebab menu; confirm the badge and stat bar flip to
   `Running` live, cross-checked with `systemctl --user status`.
5. Open the log viewer; compare against `journalctl --user -u <name>.service`.
6. Stop, disable, delete; confirm the file and generated unit are gone and
   the counts update without a reload.
7. Submit an intentionally invalid file (e.g. missing `[Container]`); confirm
   a clear error with entered content preserved and no partial write.

## Releasing

Pushing to `main` never publishes anything by itself. A **protected `release`
branch** is the trigger: merging into it runs `.github/workflows/release.yml`,
which derives the version straight from `Cargo.toml` (no tag to type by
hand), re-runs the full test suite as its own gate, builds x86_64/aarch64
Linux binaries, and publishes them as a GitHub Release — the same one the
Settings page's self-update check looks for.

1. Bump `version` in `Cargo.toml`, PR that to `main` as usual, merge.
2. Open a PR from `main` into `release`. `ci.yml` runs on it like any other
   PR; `release` is branch-protected to require it green (and typically a
   review) before the merge button unlocks — see [AGENTS.md](AGENTS.md) if
   you're setting that protection rule up for the first time.
3. Merge it. That push to `release` builds and publishes `vX.Y.Z`
   automatically — watch the Actions tab.

Re-running the workflow (or merging a docs-only PR into `release` with no
version bump) is a safe no-op: it checks whether `vX.Y.Z` is already
released and skips the build if so, rather than re-publishing or failing.

Never push to `release` directly — always through a PR from `main`, so the
two branches never drift into having different content merged in a
different order.

## Credits

Logo: [Font Awesome Free](https://fontawesome.com) `wand-sparkles`, licensed [CC BY 4.0](https://fontawesome.com/license/free).
