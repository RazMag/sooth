# Changelog

All notable changes to sooth are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and sooth uses
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- **Deep Moss look (v2 work in progress).** The dashboard uses the new
  Deep Moss palette in both themes: neutral grey surfaces, a deep moss
  accent on buttons, links and the active page, and a light-to-deep moss
  gradient on accent pieces only. Healthy status is teal, so it never reads
  as a button. The sidebar is grouped into Fleet, This machine and
  Configuration sections.
- **Status reads word first.** The Status column says "Running" with how
  long it has been up, or "Failed" with the exit code and when it failed.
  It now comes right after the name in every list, and Services shows Boot
  and Auto-update as their own columns ("on" / "off" / the policy) instead
  of icons.

### Added

- **Machines and agents (v2 work in progress).** `sooth --agent` serves
  only this machine's API (facts, units with status, start/stop/restart,
  log tails) on `SOOTH_AGENT_BIND_ADDR`, over HTTPS with mutual TLS. Each
  sooth makes its own key on first start. The new Machines page pairs the
  hub with an agent: enter its address and the code from
  `sooth --pair-code`, check its key's fingerprint, and name it. A code
  works once for 10 minutes and can grant read-only access. Machines can be
  renamed and unpaired. The hub's pairings live in its config folder, so
  copying that folder moves the hub.
- **Every machine on one page (v2 work in progress).** Services lists the
  units of the hub and every paired machine together, under a header row
  per machine, and `?m=` (or the chips above the table) narrows it to one.
  Paired machines appear in the sidebar with a status dot, checked every 30
  seconds. Another machine's unit has its own page with its status,
  quadlet and recent logs, and Start, Stop and Restart when the hub has full
  access; the bulk bar works across machines too. A machine that stops
  answering keeps showing what it last reported, marked offline, with its
  actions off and a Retry.
- **Secrets on every machine (v2 work in progress).** With machines
  paired, Secrets shows a grid of each secret by machine: set (and whether
  anything there uses it), missing where a unit needs it, not needed, or
  unknown when the machine doesn't answer. No values cross the wire except
  the one you're setting. Add and the Set/Replace dialog take a "Set on"
  list of machines, and can restart the units using the secret on each.
  A machine that isn't answering gets the value queued: it's kept,
  owner-only, in `secret-queue.json` beside the hub's config and set the
  next time the machine answers (the hub checks every 30 seconds).
- **Compare a unit across machines (v2 work in progress).** A unit page
  has *Compare…* when another machine has the same file. It opens the file
  from both machines side by side, with matching lines aligned and the
  lines that differ marked, plus a picker for either side.
- **Image drift (v2 work in progress).** A container that runs a different
  image on one machine than on another (its `Image=`, or its `.image`
  quadlet's) gets an "image differs" badge on Services, linked to the
  comparison. The Overview's Needs you lists each one with its images per
  machine. Other machines' images come from what they last listed, so
  nothing extra is asked of them.
- **Host variables on every machine (v2 work in progress).** With
  machines paired, the Environment tab shows each `${NAME}` on every
  machine: its value there, "pending" when the running manager doesn't
  have it yet, missing where a unit needs it, or unknown when the machine
  doesn't answer. Each row says whether the value is the same everywhere
  or how many different values there are. The add form takes a "Set on"
  list of machines, a row's *Set on…* prefills it with the most common
  value and the machines missing it (or holding an odd value), and each
  cell can remove a variable sooth set there. Only names set or used on a
  machine are sent to the hub.
- **Registries on every machine (v2 work in progress).** With machines
  paired, Registries shows each registry login on every machine: saved,
  "until reboot" for a session-only login, saved with a session login
  overriding it, not logged in, or unknown when the machine doesn't answer.
  Usernames only, never passwords. The login form takes a "Log in on" list
  of machines (one that isn't answering, or that the hub can only read,
  can't be picked: a password is never queued), a row's *Log in on…*
  prefills it with the machines still missing a saved login, and each cell
  can log out there.
- **Make permanent.** A session-only registry login (from a plain
  `podman login`, gone at reboot) has a Make permanent button, on this hub
  and on each machine, that saves it to `~/.config/containers/auth.json` as
  it is, without asking for the password again.
- **Bulk actions across machines, with a plan first (v2 work in progress).**
  The Services bulk bar works on ticked rows from any machine and now
  shows a plan before it changes anything: each unit under its machine,
  what will happen to it, and which ones are skipped and why (already
  running or stopped, already in that folder, the machine isn't answering,
  read-only access, another sooth version, a Git Sync folder). Run carries
  out the plan as it stands then. New in the bar: *Move to folder*, *Copy
  to machine* (the same file in the same folder on another machine,
  including this hub, with its environment variables; the plan warns when
  a copy names a pod, network or volume the target lacks, and copies are
  written but not started), and *Check for newer tags* for the ticked
  containers' pinned images.
- **Create units on chosen machines (v2 work in progress).** Once the hub
  has paired machines, the New unit form asks where to create the unit
  (this hub is ticked by default) and says, as you type, whether each
  chosen machine is ready or already has a unit of that name. Each machine
  checks the file itself; if some refuse it, the form comes back saying
  where it was created and why not elsewhere, with only those machines
  still ticked. Environment variables go along to each machine.
- **Update sooth on other machines (v2 work in progress).** Machines has
  an update button per machine (with full access) that has its agent
  install the latest sooth release and restart into it, while its services
  keep running. A machine running an older sooth than the hub says so, and
  one on another agent API version can still be updated this way. Agents
  also follow their own `[self_update]` mode, which each machine's row now
  shows beside its version (Off, Notify or Auto, plus a newer release its
  last check found) and which the hub can change from there with full
  access; the hub's own setting sits beside its version too. *Update
  everything* updates every machine the hub may change, then the hub
  itself last, and keeps the hub on its version if any machine failed.
- **Live updates from other machines (v2 work in progress).** Agents now
  stream their changes to the hub, so Services, the Overview, Ports and
  another machine's unit page redraw within a second when a unit there
  starts, stops, fails or its file changes, instead of every 30 seconds.
  Other machines' starts, stops and failures show up in the Activity feed
  too, marked with the machine's name.
- **Change units on other machines (v2 work in progress).** Another
  machine's unit page has Edit, a group picker and Delete when the hub has
  full access. Edit opens the quadlet's text in the same editor as this
  hub's units; the machine checks the file before saving it, and a refused
  file comes back with the reason. Deleting a container also removes its
  environment file there. Environment variables of a unit on another
  machine can't be edited from the hub yet.
- **Machine details and connection state (v2 work in progress).** The
  Machines page shows each machine's sooth version, how the hub reaches it
  (HTTPS or SSH), its latency and key, and when an offline machine last
  answered. A machine whose sooth speaks another agent API version is
  shown read-only, with which side to update. The sidebar says
  "Reconnecting to this hub…" while the browser's live connection is
  down, and which machines aren't answering.
- **Rotate this hub's key (v2 work in progress).** *Rotate key* beside the
  hub's key on Machines gives the hub a new one and tells every machine.
  A machine that's offline is still called with the old key and is told
  when it comes back; the old key is deleted once every machine knows the
  new one.
- **Rotate a machine's key (v2 work in progress).** Machines has a key
  button per machine that has its agent make a new key and switch to it
  while running. The hub saves the new key first and accepts either until
  the switch is confirmed, so a dropped connection is finished at the next
  check. Other hubs paired with that machine are named, since they have to
  pair again.
- **Overview and Ports cover every machine (v2 work in progress).** The
  Overview has a card per machine, counts every machine's services in its
  headline and tiles, and lists failed units and machines that aren't
  answering under "Needs you". Ports shows each paired machine's published
  ports under its own heading, with conflicts checked per machine and port
  links that open that machine's address. Both take `?m=` and the machine
  chips, like Services.
- **SSH links (v2 work in progress).** A machine can be added as
  `ssh://user@host` when the hub reaches it over SSH but not on the agent's
  port. The hub keeps an SSH tunnel to the agent's loopback port, with its
  own key (shown on the Machines page and by `sooth --ssh-key`), and
  reconnects when it drops; an offline SSH machine says what `ssh` reported.
- **Overview page.** The home page now says how many services are up,
  with tiles for running, failed, newer image tags and Git Sync, a card for
  this machine, and a "Needs you" list of problems with the action that
  fixes each. Services moved to `/services`.
- **Activity feed.** The Overview lists units failing, recovering,
  starting and stopping, and Git Sync updates and failures, newest first,
  with an All / Problems / Changes filter. It's kept in `activity.jsonl`
  beside the config file (the last 500 entries), so it survives restarts.
- **Flat layout.** Every list can show its units in one name-sorted list,
  next to Pods and Directories, with chips naming each unit's pod and
  folder.
- **Secrets & env.** Secrets, Registries and host variables (the old
  Environment page) are one sidebar entry with three tabs, since all three
  are values that stay on this machine.
- **Images & tags page.** Every pinned container with a newer tag in one
  table, with the same Switch menu as its Services row and the tag check's
  status. The Overview's "Review tags" opens it.
- **Health checks show.** A running container with a `HealthCmd=` shows
  podman's verdict (healthy / unhealthy / starting) beside its status on
  Services, and an unhealthy one is listed under "Needs you".
- **Start from a template.** The New container, volume, network and
  image pages offer starter quadlets (a web app, an app with a data
  volume, a database with a secret, a run-once job, a bind-mounted folder,
  an internal network, ...) to open the editor with.
- **Port conflicts up front.** The Ports page opens with a card for each
  host port claimed more than once: who holds it, which stopped unit would
  fail to bind, and a button to change that unit's port.
- **Machine page.** "This machine" in the sidebar is now one entry, a
  page with this host's facts (architecture, OS, podman and sooth versions,
  quadlet folder), its health checks, the podman and git versions, and a
  tile per resource. Volumes, Networks, Images & builds and All units are
  its tabs.
- **Unit pages have tabs.** Overview, Config and Logs. The Logs tab opens
  the live journal tail the first time you look at it, and the open tab is
  kept in the URL (`#config`, `#logs`).
- **Bulk actions on Services.** Tick rows to get a bar with Restart,
  Start and Stop for all of them at once.
- **Filter Services by state.** An All / Running / Stopped / Failed switch
  above the Services table shows only the units in that state.

## [1.1.0] - 2026-10-23

### Added

- **Log in to private registries.** A new Registries page logs in to a
  container registry, so containers can use private images. The login is
  saved to `~/.config/containers/auth.json`, so it still works after a
  reboot. A plain `podman login` doesn't survive a reboot, because it saves
  under `$XDG_RUNTIME_DIR`. The page lists each registry you're logged in to
  and its username, flags logins that will be lost at reboot, and can update
  or remove each one. podman checks the credentials with the registry
  before saving them.

## [1.0.2] - 2026-10-21

### Fixed

- **A git sync switched to another branch stopped picking up new commits.**
  After editing a sync to track a different branch, it showed "Up to date"
  at the commit it switched to, even after the branch moved on, and "Sync
  now" didn't help. Every check now fetches the tracked branch explicitly.
  Syncs already in this state catch up on their first check after
  upgrading.

## [1.0.1] - 2026-10-21

### Added

- **Pick a git sync's branch from a list.** The Branch field on the Git
  Sync page used to be a free-text box. Once you enter a remote, sooth now
  asks it for its branches and shows them in a dropdown, with the remote's
  default branch marked. "Remote default" is still the first choice, and it
  keeps a sync on whatever the remote's default branch is. Editing a sync
  lists the remote's branches with the tracked one selected. If that branch
  has been deleted on the remote, it stays in the list marked "(not on
  remote)". Private `https://github.com/...` remotes use the GitHub token
  from Settings, just like a clone. If the branches can't be listed, you get
  the old text box back with git's error.

### Changed

- **Adding and editing a git sync happens in a dialog.** "+ Git sync" in
  the page header opens the Add form, and each sync's Edit button opens the
  same kind of dialog, both laid out in two columns. The Add dialog reopens
  with your values if the add fails. An open Edit dialog no longer closes
  when a sync's status updates, and a rejected change shows its error in the
  dialog instead of a browser alert.

### Fixed

- **A rejected git sync edit no longer breaks the sync.** Changing a sync's
  remote to one that couldn't be fetched was refused, but the checkout was
  left pointing at the bad URL. Every check after that failed until the
  checkout was fixed by hand. The previous remote is now put back.

## [1.0.0] - 2026-10-21

### Added

- **See when a pinned container has a newer version, and switch to it.** A
  container whose image names a version tag (`nginx:1.25.3`,
  `postgres:16.4-alpine3.20`, `ghcr.io/home-assistant/home-assistant:2026.9.3`)
  rather than `latest` now gets a badge on its row in the Services list once
  the registry has a newer tag of the same kind. Click it to see the newest
  patch, the newest in the same major version and the newest overall, each
  with a **Switch** button. Switching pulls the new image first, so a failed
  pull changes nothing. Then it rewrites the tag in `Image=`, reloads, and
  restarts the container if it was running or failed. If the tag lives in an
  `.image` quadlet that several containers share, the menu says so, and
  switching moves all of them. Only tags with the same shape are compared
  (the same `v` prefix, the same number of parts, the same suffix such as
  `-alpine`), and prereleases like `-rc1`, `2026.11.0b3` or `.dev` builds
  are never offered. Switching is refused for a container in a git-synced
  directory, since the next sync would put the old tag back.
- **A background check for pinned images, on by default.** Sooth looks up
  the tags of each pinned image's registry once a day, and straight away for
  a container you've just added. The Settings page's Updates section has a
  new "Pinned image tags" card with an on/off switch, the interval and a
  "Check now" button. Changes apply immediately. A row's "Check for update"
  also re-checks its tags. This means sooth now contacts your image
  registries on its own. Turn the check off in Settings if you don't want
  that.

## [0.6.2] - 2026-10-20

### Fixed

- **Port assignments and host-network ports survive a git sync.** Since
  0.6.0 these were saved as `X-Sooth-ServesPort=` / `X-Sooth-HostPort=`
  lines in the container's quadlet file. In a git-synced directory that is
  a local edit, and the next sync that brought in a new commit reset the
  file and threw it away. Sooth now keeps them in its own file,
  `.sooth/port-notes.toml` in the quadlet directory, so quadlet files are no
  longer touched and nothing is reloaded when you change them. A unit's
  entry is dropped when the unit goes: deleted in sooth, deleted upstream
  and removed by a git sync, or removed along with its git sync. Lines
  written by 0.6.0 or 0.6.1 are no longer read: assign those ports again on
  the Ports screen, and delete the old lines if you like.
- **A container you stop no longer shows as failed.** A container that
  takes longer than podman's stop timeout to shut down (or ignores SIGTERM)
  is killed, exits with status 137, and systemd marks it failed. When sooth
  stops a unit and the stop leaves it failed, sooth now resets it to
  inactive. The exit status is still in the unit's log. A unit that crashes
  on its own still shows as failed. Containers already showing as failed
  stay that way until you start them again.

## [0.6.1] - 2026-10-17

### Added

- **List the ports of host-network containers.** A container with
  `Network=host` uses the host's ports directly, so it has no
  `PublishPort=` lines and sooth used to show no ports for it. The Ports
  screen now has a "Host network" table listing these containers, where
  you can add the ports each one listens on (`8080`, `53/udp` or a range
  like `8000-8010`) and remove them again. They then appear in the ports
  table, flagged like any other port if they clash with another unit's
  published port, and as `8080 host` pills on the Services list and the
  container's page. That page also links to the Ports screen to add or
  change them. This only changes what sooth shows: the ports are saved as
  `X-Sooth-HostPort=` lines in the container's `[Unit]` section, which
  podman and systemd ignore, so nothing is restarted.

## [0.6.0] - 2026-10-16

### Added

- **Assign a pod's published ports to its containers.** On the Ports screen,
  each port a pod publishes now shows which of its containers it reaches,
  with a small control to change that. "auto" matches the container that
  declares the port (`ExposeHostPort=` or its image's `EXPOSE`). Picking a
  container marks the port "assigned" to it, and the choice wins over any
  automatic match. A port no container declares stays on the pod and reads
  "assign…". The Services list puts each port on the row of the container it
  is assigned to. Assigning only changes what sooth shows: it is saved as an
  `X-Sooth-ServesPort=` line in the container's `[Unit]` section, which
  podman and systemd ignore, so nothing is restarted.

- **See why a port is shown where it is.** An ⓘ icon next to each pod
  port's container shows a tooltip on hover or keyboard focus, saying
  whether the port was assigned by hand, matched by `ExposeHostPort=`, or
  matched by the image's `EXPOSE` (naming the image). The Services list's
  port pills give the same explanation on hover.

- **A pod member's page lists its ports.** A container in a pod can't
  publish ports of its own, so its Overview "Ports" used to stay empty. It
  now lists the pod's ports that reach this container, each with its ⓘ
  reason, names the pod, and links to the Ports screen to change them.

## [0.5.0] - 2026-10-12

### Added

- **Check a container's image for updates** from its row's ⋯ menu. "Check
  for update" asks the registry whether the image's tag now points to a newer
  image, without downloading it. If there is one, an **Update** button pulls
  it and restarts the container so it runs the new image; a stopped container
  stays stopped and uses the new image on its next start. Images pinned to a
  digest and local (`localhost/`) images can't be checked, and containers
  built from a `.build` file don't get the option.

- **Git Sync keeps running units in step with the repo**: when a sync pulls
  new configuration for a container, pod or kube unit (its quadlet file or a
  `.d/` drop-in), sooth restarts that unit so the change takes effect. Only
  running or failed units are restarted; stopped ones stay stopped. A newly
  added unit is started if it would be running after a reboot anyway: it is
  enabled in its `[Install]` section, or it joins a running pod. That
  includes the units a newly added sync clones. A pod's changes, such as a
  new `PublishPort=`, apply by restarting the pod together with its
  containers, each restarted only once. When a unit
  is deleted from the repo, sooth stops it before removing its file, so its
  container is cleaned up rather than left running. Volumes and networks are
  never stopped or removed, and their data is kept.

### Fixed

- A row's ⋯ menu no longer runs off the page: near the bottom of a long list
  it opens upward, and it stays inside the window when a wide table is
  scrolled sideways.

## [0.4.1] - 2026-10-04

### Changed

- Auto-update has its own icon (an upward arrow in a circle), on list rows and
  the detail page, so it no longer looks like the restart action.

### Fixed

- In Firefox, the tree's branch lines no longer break above and below a tall
  row, such as one with a long port list.

## [0.4.0] - 2026-10-04

### Added

- **Pods and Directories layouts** for every unit table (Services, Volumes,
  Networks, Images, All units), switched from the toolbar and remembered per
  browser.
  - **Pods** (the default) draws a branch tree. Each pod heads the units it
    owns, a resource several pods share shows as a linked leaf under each of
    them, and everything else hangs off a "Standalone" heading.
  - **Directories** shows your group folders, with a chip naming each unit's
    pod. Dragging units between groups and "Add group" live here.
- A pod row on the Services table counts its running containers, updated
  live.
- A container's row links the volumes, networks, and image or build it uses.
- The Services table has an Image column; the Images table has a Used by
  column.

### Changed

- Each row starts with a colored kind icon, replacing the Kind and Type
  columns.
- Pod and folder rows are shaded and connected to their units by branch
  lines. The table sits in a rounded card.
- Autostart and auto-update show as small icons next to a row's status.
  Hover them for details.
- Volumes list "Used by" before "Driver", and Networks list "Subnet" first.
- A pod's Ports cell says "4 served by members" instead of "4 ports on its
  containers" for the ports shown on its member containers.

## [0.3.6] - 2026-10-04

### Added

- **Pods in every unit table**: a pod row now heads the units it owns: its
  member containers, plus any volume, network, image or build that only that
  pod uses. Shared or unused resources stay at the top level. The Volumes,
  Networks, Images and All units tables show a pod whenever it owns something
  there. Pod rows collapse separately from groups (expanded by default,
  remembered per browser), and filtering keeps a matching unit's pod visible.
- **Logo and favicon**: a wand-sparkles mark beside the wordmark (sidebar,
  mobile top bar, login page) and as a favicon that follows the light/dark
  accent color.

### Changed

- On the Services list, a port a pod publishes now shows on the member
  container that serves it. Only ports no member serves stay on the pod row,
  with a note saying how many moved. A pod's detail page still lists all of
  its ports.
- A pod row shows its unit count by kind ("2 containers, 1 volume") on its
  second line instead of as a pill next to the name.
- Long port lists fold after four mappings behind a "+N more" toggle, in the
  tables and on the detail page's Overview. File names no longer wrap.
- The product name is capitalized as "Sooth" throughout the UI.

### Fixed

- Matching a pod's port to the member that serves it now reads
  `ExposeHostPort=`. 0.3.5 looked for `ExposePort=`, which isn't a quadlet
  key, so it always fell back to the image's `EXPOSE` or to every member.
- Filtering now shows matching units inside collapsed groups.

## [0.3.5] - 2026-09-27

### Added

- **Unit logs grouped by run**: each restart starts a new run, marked by a
  "New run" divider. A "Latest run only" toggle (on by default, remembered
  per browser) hides earlier runs' output, including live lines as soon as
  the new run logs. Timestamps are shown in your browser's local time.

### Changed

- The Ports screen's Owner column is now **Container**: a port published by
  a pod names the member container(s) serving it, based on their
  `ExposePort=` or their image's `EXPOSE`. A member whose image isn't pulled
  yet gets a "Pull image" button.
- Port collision notes name the conflicting units and flag only the
  colliding mapping, not every port of the file.

### Fixed

- Live log lines containing carriage returns (e.g. progress bars) no longer
  gain extra blank lines; they render the same as after a reload.

## [0.3.4] - 2026-09-23

### Fixed

- Long values in a unit's detail-page Overview card (file path, a nested
  group's name, secret and host variable names with their "missing" badges)
  no longer spill past the card's edge. Secrets and host variables are now
  listed one per line.

## [0.3.3] - 2026-09-23

### Added

- **Missing host variables** are flagged like missing secrets: a unit that
  references a `${NAME}` the systemd user manager doesn't have gets a
  "missing" badge on its detail page and its Git Sync card, with a link that
  opens the Environment page's add form prefilled with the name.
- **Missing secrets and host variables in the unit tables**: each row shows
  an "N missing" badge naming what isn't set.

## [0.3.2] - 2026-09-23

### Added

- **GitHub token status** on the Settings page and the Git Sync add form:
  shows whether a token is in use (with its last 4 characters), none is
  saved, or a newly saved/removed token is waiting for a restart.

### Changed

- The GitHub access token setting moved into Settings' "Security &
  sessions" section.

### Fixed

- Adding a git-sync with no group chosen silently did nothing (the browser
  logged "The invalid form control with name='group' is not focusable");
  it now opens the group picker instead. An empty required group field
  reads "choose a group…" rather than "root".

## [0.3.1] - 2026-09-23

### Added

- **Secrets page** (`/secrets`) over this user's podman secret store: add,
  replace, and delete secrets, and see which units use each one. Values are
  piped to podman on stdin and never logged. Each row shows a masked value
  with an eye button to show or hide it, a copy button, and Replace.
- **Restart on replace**: saving a secret can restart the units using it
  (running and failed ones; stopped units stay stopped), and each row has a
  restart action for doing it later.
- **Missing-secret warnings**: a `Secret=` that names a secret podman doesn't
  have is flagged on the Secrets page (with a Set action), on the container's
  detail page, and as a "N missing" badge on the Git Sync card of the group
  it's in.
- The editor's insert panel lists stored secrets and inserts a
  `Secret=NAME,type=env,target=NAME` line on click.
- README section on keeping secrets out of git-synced repos: commit only
  `Secret=` names and set the values on the host.

### Changed

- Deleting a secret is refused while any quadlet still references it.

## [0.3.0] - 2026-09-23

### Added

- **Pod resource forms**: the New/Edit Pod pages can attach existing
  containers, networks, and volumes, or define new ones inline. Each new
  resource is saved as its own quadlet file and wired into the pod in one
  submission.
- **Edit pod members in place**: the Edit Pod page has a Members section with
  an editor for every container in the pod, saved to each container's own
  file.
- **Private Git Sync repos**: a GitHub access token set on the Settings page
  authenticates `https://github.com/...` remotes. The token never appears on
  a command line or in the checkout's `.git/config`, and is only sent to
  github.com.
- **Move or rename a synced group** in place; the sync keeps running under
  the new path.
- Sidebar shows the running version, and the theme toggle gains a "System"
  option that follows the OS light/dark preference.
- Startup log includes a clickable URL alongside the bind address.

### Changed

- "+ Add group" opens a small popup instead of expanding the toolbar.
- The host-variable panel floats beside the editor on every New/Edit page.
- The Git Sync form's group field uses the same picker as the pod forms.

### Fixed

- The detail page's move-to-group dropdown now closes on an outside click.

[Unreleased]: https://github.com/RazMag/sooth/compare/v1.1.0...HEAD
[1.1.0]: https://github.com/RazMag/sooth/compare/v1.0.2...v1.1.0
[1.0.2]: https://github.com/RazMag/sooth/compare/v1.0.1...v1.0.2
[1.0.1]: https://github.com/RazMag/sooth/compare/v1.0.0...v1.0.1
[1.0.0]: https://github.com/RazMag/sooth/compare/v0.6.2...v1.0.0
[0.6.2]: https://github.com/RazMag/sooth/compare/v0.6.1...v0.6.2
[0.6.1]: https://github.com/RazMag/sooth/compare/v0.6.0...v0.6.1
[0.6.0]: https://github.com/RazMag/sooth/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/RazMag/sooth/compare/v0.4.1...v0.5.0
[0.4.1]: https://github.com/RazMag/sooth/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/RazMag/sooth/compare/v0.3.6...v0.4.0
[0.3.6]: https://github.com/RazMag/sooth/compare/v0.3.5...v0.3.6
[0.3.5]: https://github.com/RazMag/sooth/compare/v0.3.4...v0.3.5
[0.3.4]: https://github.com/RazMag/sooth/compare/v0.3.3...v0.3.4
[0.3.3]: https://github.com/RazMag/sooth/compare/v0.3.2...v0.3.3
[0.3.2]: https://github.com/RazMag/sooth/compare/v0.3.1...v0.3.2
[0.3.1]: https://github.com/RazMag/sooth/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/RazMag/sooth/compare/v0.2.1...v0.3.0
