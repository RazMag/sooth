# sooth v2 frontend plan

> **Subject to change.** This records where the design stands after the mockups, so
> building can start from something concrete. Expect screens, wording and values to
> move once they are used with real machines. Section 9 lists what isn't drawn yet,
> and section 10 what is still open. When something changes, change this file in the
> same commit.

Companion to [v2-plan.md](v2-plan.md), which covers the architecture, the write
path, git and updates. If the two disagree about the interface, this file wins;
about anything else, that one does.

The mockups are a canvas called "Sooth v2 interface", page "Style 1, dark green",
private to the maintainer. They use sample data, and this file is meant to be
enough without them.

## 1. How firm each part is

| Part | State |
|---|---|
| White top bar, list with a side panel, quadlet locked until **Edit** | Chosen |
| Dark green accent | Chosen, over blue (`#2558d4`) |
| Six sections, with Resources for volumes, secrets and the rest | Proposed, drawn |
| Colours, sizes and spacing in section 2 | Taken from the mockups; adjust freely |
| Overview opens first, with memory bars for each machine | Chosen |
| Darker borders on fields | Chosen |
| Folders in Apps can be collapsed | Chosen, not drawn yet |
| Component and file structure | Proposed, untested |

## 2. Style

### 2.1 Direction

A management tool for servers: calm and roomy, but clear and high contrast, with
technical details where they help. Two earlier rounds mark the limits. One was too
soft: tinted cards, large radii, little contrast. One was far too technical: dense,
monospace everywhere.

1. **White surfaces, thin lines.** Structure comes from borders and spacing, not
   tinted cards or shadows. Only things that float have a shadow.
2. **One accent.** Green marks what is selected, what is the main action, and
   where you are. Nothing decorative.
3. **Colour for problems.** Red means failed, amber means needs attention. A page
   with no problems has neither.
4. **Bold for names, grey for details.** A row can be scanned by its first column.
5. **Monospace only for text from a file or a machine:** quadlets, logs, file
   names, error messages. Not for tags, ports or numbers in tables.
6. **Plain words.** "Starts at boot", not "WantedBy=default.target". The quadlet
   tab has the exact version.

### 2.2 Colour

Every colour is a token. Components never contain a hex value.

| Token | Light | Dark | Used for |
|---|---|---|---|
| `ground` | `#ffffff` | `#13161b` | Page |
| `surface` | `#ffffff` | `#1a1e24` | Top bar, panels, tables, buttons, fields |
| `raised` | `#f4f5f7` | `#232830` | Table headers, folder rows, section headings, segmented controls |
| `ink` | `#181b21` | `#eef0f3` | Text |
| `muted` | `#565c68` | `#a5adb9` | Labels, secondary text, line numbers |
| `line` | `#e6e8ec` | `#2a3038` | Lines between rows |
| `line-strong` | `#cfd3da` | `#434b57` | Borders of boxes and buttons |
| `line-field` | `#878e9b` | `#6b7585` | Borders of anything you type in |
| `accent` | `#14532d` | `#86cfa3` | Links, current tab, logo, bars, focus ring, `[Section]` names |
| `accent-fill` | `#14532d` | `#1f6b43` | Main buttons, switches |
| `on-accent` | `#ffffff` | `#ffffff` | Text on `accent-fill` |
| `accent-soft` | `#e1eee6` | `#1c3a2a` | Selected row, count badges, "18 available" |
| `ok` | `#1d8a55` | `#45c986` | Running dot |
| `bad` | `#b3261e` | `#ff9a93` | Failed, delete |
| `bad-soft` | `#fcebea` | `#3b2022` | Failed row and notice |
| `warn` | `#7a5200` | `#f0c674` | Needs attention |
| `warn-soft` | `#fdf2d8` | `#3a2f16` | Attention row and notice |
| `added` | `#dcf3e4` | `#173b29` | Added lines in a diff |
| `added-ink` | `#0f5c36` | `#8fe6b6` | Text of added lines |

- **The accent needs two tokens.** In dark mode text and lines need a pale green,
  but white text on it is unreadable, so buttons use a deeper one.
- **Accent and "Running" are both green.** Status therefore always has a dot *and*
  a word, `ok` is brighter than the accent, and the accent is never used for status.
- Removed diff lines use `bad-soft` and `bad`.
- Themes: System, Light, Dark. System is the default.

Measured contrast:

| Pair | Light | Dark |
|---|---|---|
| `ink` on `surface` | 17.2 | 14.7 |
| `muted` on `surface` | 6.7 | 7.4 |
| `muted` on `accent-soft` (selected row) | 5.6 | 5.5 |
| `accent` on `surface` | 9.1 | 9.1 |
| `on-accent` on `accent-fill` | 9.1 | 6.5 |
| `bad` on `bad-soft` | 5.7 | 7.3 |
| `warn` on `warn-soft` | 6.2 | 8.2 |
| `ok` on `surface` | 4.4 | 7.9 |
| `line-field` on `surface` | 3.3 | 3.6 |
| `line-strong` on `surface` | 1.5 | 1.9 |

Text needs 4.5. `ok` in light mode falls just short, so it is for dots only and the
word beside it uses `ink`. WCAG asks for 3 at the edge of an input field, which is why
fields have their own, darker border. It is for text fields, the filter, and the quadlet
and env file boxes while they can be edited; everything else keeps the thin lines.

### 2.3 Type

Geist for the interface, Geist Mono for code, both under the OFL licence. They are
served by sooth itself, from `@fontsource-variable/geist` and
`@fontsource-variable/geist-mono` (29 KB and 23 KB for the Latin files). The mockups
load them from Google; the app must not contact any outside host.

| Use | Size | Weight |
|---|---|---|
| Overview headline | 30 px | 700 |
| Page title | 26 px, spacing -0.015em | 700 |
| Side panel title | 24 px, spacing -0.015em | 700 |
| Dialog title | 21 px | 700 |
| Box and section heading | 18 px | 700 |
| Folder name in a list | 16 px | 700 |
| Body, table cells, buttons | 15 px, line height 1.45 | 400, 500 or 600 |
| Table headers, labels, help text | 14 px | 500 |
| Badges, keyboard hints | 13 px | 600 or 700 |
| Code and logs | 14 px, line height 24 px | 400 |

Nothing is smaller than 13 px, except the phone tab labels at 12 px. Numbers in
columns are right-aligned with `tabular-nums`.

### 2.4 Size and space

| Thing | Value |
|---|---|
| Top bar | 56 px high, 3 px accent line under the current section |
| Page width | up to 1312 px; Settings up to 880 px; Apps, Resources and Machines use the full width |
| Page padding | 24 px at the sides, 20 px in side panels |
| Table row | 45 px, one line |
| Buttons and fields | 38 px; 44 px on phones |
| Radius | 8 px; 12 px for dialogs; 5 to 6 px for controls inside another box |
| Gap between boxes | 16 to 20 px |
| Shadow | Menus `0 10px 30px`, dialogs `0 18px 50px`; nothing else |
| Icons | Lucide, 14 to 20 px, stroke 2 |

### 2.5 Building blocks

| Block | Rules |
|---|---|
| **Button** | Main (filled), normal (border), quiet (no border), danger (red text, normal border). At most one main button per view |
| **Status** | Dot and word. Failed is also bold and red |
| **Badge** | Count, "18 available" (`accent-soft`), "1 missing" (`warn-soft`) |
| **Notice** | Tinted box with what happened, the reason, and the button that helps. Red or amber |
| **Table** | Bordered box, `raised` header, 45 px rows, selected row in `accent-soft`. Long names are cut with "…" and shown in full on hover and in the panel |
| **Folder row** | `raised`, with the name, where it runs, and a ⋯ menu |
| **Facts** | Label above value, in a wrapping row, at the top of a panel |
| **Segmented control** | For 2 to 4 short choices, such as All, nas, vps |
| **Tabs** | Accent line under the current one |
| **Side panel** | Same white surface, one line on its left, title and actions at the top, expand and close at the right |
| **Dialog** | Up to 640 px. For confirming and short forms only |
| **Menu** | 240 px, danger last |
| **Code box** | File name, "Read-only" with a lock, **Edit**. While editing: accent border, "Editing" on a tinted header, Cancel and **Review changes** |
| **Toast** | Tinted `accent-soft` line that confirms something that worked. Failures stay on the page as a notice |

### 2.6 Wording

- Sentence case. Buttons say what they do: "Sign out", not "OK".
- An error says what happened, then what to do.
- Podman and systemd names stay as they are: quadlet, pod, volume, secret.
- v1's "Environment" is **Variables**, "group" is **folder**, "journal" is **logs**.
- Times are relative up to a week ("14 min ago"), then dates ("9 Dec"), with the
  full time on hover.
- Say "Unknown" rather than guess.

## 3. Structure

Six sections in the top bar. On the right: each machine's connection state, and
**Jump to** (Ctrl+K).

| Section | Shows |
|---|---|
| **Overview** | Problems first, then each machine's containers by memory, updates, and recent activity |
| **Apps** | Every container on every machine, by folder, pod or machine, with the side panel |
| **Resources** | Volumes, Networks, Images, Ports, Secrets, Variables, Registries |
| **Updates** | Major versions to decide on, automatic updates per machine, what each container follows |
| **Machines** | Per machine: Overview, Git syncs, Timers, Defaults, Alerts |
| **Settings** | Theme, password, version checks, git, sooth's own version, server |

### 3.1 Addresses

Everything you can look at has an address, so reload, back and bookmarks work.

```text
/                                             Overview
/apps?by=folder&machine=nas&q=jelly           list, with its filters; also show=volumes, trouble=1
/apps/nas/jellyfin.container?tab=logs         same list, panel open
/apps/nas/jellyfin.container?tab=logs&full=1  panel as a page
/resources/secrets/nas/cloud-db-password
/new?kind=container&machine=nas&folder=home
/updates
/machines/nas/syncs
/settings
```

A unit is addressed by machine and file name. Podman already requires file names to
be unique on a machine, so its folder is not part of the address and moving it
breaks no link.

### 3.2 Where v1's features go

| v1 | v2 |
|---|---|
| Services, with Pods and Directories layouts | Apps, grouped by folder, pod or machine |
| Row ⋯ menu | Panel ⋯ menu, and the same menu on the row |
| Group ⋯ menu | Folder row ⋯ menu |
| Detail page | Side panel; expands to a page |
| Pod page | The pod button on its folder row opens the pod in the same panel |
| New quadlet, new pod, pod picker | One New page for all seven kinds |
| `env/<name>.env` editor | **Env file** tab |
| Volumes, Networks, Images, Ports | Resources |
| Secrets, Environment, Registries | Resources (Secrets, Variables, Registries) |
| Missing secret or variable badges | Badge on the row, amber mark in Resources, notice on Overview |
| Git Sync | Machines, Git syncs tab |
| Pinned tag check | Updates; how often is in Settings |
| Settings health card (D-Bus, generator, linger) | Machines, Overview tab, for each machine |
| Settings, self-update, theme, log out | Settings |
| Drag and drop between directories | Dropped: use **Move**, for one or several |

## 4. Screens

### 4.1 Overview

- The headline is the state in one sentence: "1 container failed, 11 running".
- One red notice per failed container, for five at most and then a link to the rest, with systemd's result, the last error line,
  **View logs** and **Restart**.
- One amber box, "4 configuration warnings", for what can fail at the next start: a secret with no value, a port
  used twice, a registry login lost at restart, a failed sync, a machine offline.
- Each machine lists its containers with memory bars, all on one scale. Those with a problem
  come first, and after twelve there is a link to Apps.
- After an upgrade from v1, one amber box each for folders that v1 updated from git and for ports
  noted only in v1's own file, with a link to the guide. **Review change** puts a port into its
  quadlet. Each goes away once it's set up again.
- **Updates** has what needs a decision and what will happen by itself.
  Built: how many images have a new version, whose update didn't work, and what podman will
  update by itself, with a link to the page.
- **Activity** (built) is read from the journal, podman's last update run and the syncs when
  Overview is open. sooth stores none of it, so it goes back only as far as those do, and
  7 days at most. Repeated failures are one line, and so are many containers that start at
  about the same time, as after a boot. Of a sync it knows only the last commit.

### 4.2 Apps and the side panel

- Columns: name, image, status, ports, CPU, memory, uptime. With the panel open:
  name, image, status, memory.
- Filter by text (name, image, folder), machine and kind. Containers are shown first;
  pods, volumes, networks and images are one choice away. **Problems** leaves only what
  has failed, keeps restarting or isn't loaded, and shows how many there are. Update
  available and changed come with updates and git.
- Text and Problems open all groups while they're on, so nothing found stays hidden.
- Folders, pods and machines can be collapsed. All start open, and the browser
  remembers what was closed. A closed one still shows its count and anything failed.
- An empty folder is listed too, when grouped by folder and nothing is filtered.
- Folder rows have a ⋯ menu: **Rename**, which can also put it into another folder, and
  **Remove**, only when nothing at all is in it. What can't be chosen says why.
- Rows have a checkbox, a restart button and ⋯. Selecting some shows a bar with
  start, stop, restart, update and move. Each button says how many it applies to. The
  bar counts the results, and what failed is said at its row. **Update** downloads the newest
  build for the tag each one has, and restarts only those that run an older one. The ⋯ menu
  is in the panel.
- CPU is in percent of one core. Memory is what systemd counts, so with cached files.
- The panel has facts at the top (machine, ports, memory, uptime, updates, at boot)
  and tabs: **Quadlet**, **Env file**, **Logs**, **Drop-ins**, **Generated**, and
  **History** in git folders.
- **History** (built) lists the last commits that changed the quadlet. Opening one shows its
  diff, and an earlier version can be opened in the editor as a change to review. Commits
  that the machine doesn't have yet are marked.
- Under the quadlet are links to its secrets and variables, and **Uses** has its volumes
  and network.
- The ⋯ menu: update now, automatic updates, start at boot, move, delete. What changes the
  quadlet opens it as a review. What can't be done says why.
- **Generated** (built) is the service podman makes of the quadlet, read-only. If there is
  none, it has podman's reason.
- If it has failed, a notice says why, with the last line of its log.
- **Logs** follow live. "Latest run only" is on by default, as in v1; earlier runs
  are dimmed and divided.

### 4.3 Editing

The write path is section 4.4 of the architecture plan. On screen:

1. The file opens read-only. **Edit** unlocks it. In a git folder sooth then looks whether
   it can push, and whether the repository has the same version as the machine. If it can't
   push, it says why, and a key or token can be set up right there.
2. The editor checks while you type. Its header, which stays in view, says how many
   lines changed and what podman rejects, and the line is marked.
3. **Review changes** shows the diff in place of the editor, with an editable commit message in a git
   folder. The final button names the result: **Save**, **Save and restart** or
   **Commit** and **Commit and restart** in a git folder. There the sync restarts what
   has changed by itself, so the button only says so. If other machines get the file from
   the same repository, the review names them: they change too.
4. Selecting another row, a tab or a section with unsaved changes is held back with
   "Finish or cancel your edit first."
5. Saving locks the file again. After a commit a notice says which machines are getting
   it, which have it, which are offline or wait for **Sync now**, and what went wrong.
   Machines with the same problem share one message.
6. If someone else has pushed another version meanwhile, both are shown, as for a file that
   was changed on the machine.

**Help while typing:** the editor offers the keys of the section one is in, and only
those the machine's podman reads. Each comes with podman's own explanation and an
example. After `Volume=`, `Network=`, `Pod=`, `Image=` and a dependency such as `After=`
it offers the quadlets of the same machine. Ctrl+Space asks for the list, Enter or Tab
takes what is marked, Esc closes only the list. Resting on a key explains it too, and
says if this podman is too old for it. Systemd's own keys have only their names, with a
link to its manual. In the read-only text the names of other quadlets are links.

What podman rejects can be saved with **Save anyway**, which never restarts. What
podman can't read can't be saved: it would take the folder's other quadlets down.

If the file changes meanwhile, a notice above the editor shows what changed there, as a
diff. **Go on with my text** compares with the new file from then on, so the review
shows what of it would be replaced. **Discard my text** drops the edit. Nothing can be
saved until one of them is chosen.

**Move** and **Delete** are in the ⋯ menu beside Restart and Stop, and
open a dialog. A quadlet that others use can't be deleted: the dialog links to them.
Moving warns if the file has paths that are relative to its folder.

A menu item that changes the file, such as start at boot, goes straight to step 3.

**Files beside the quadlet** are edited the same way, one file at a time.

- **Env file** shows the files a container names. **Create an env file** makes
  `<name>.env` next to the quadlet and adds the line for it. **Remove** takes the line out
  and deletes the file, unless another container uses it. A missing one is said in red,
  because the container can't start. Files outside the quadlet folder are only named.
- An env file line without a name before the `=` can't be saved: podman stops there.
  Nothing else is wrong to podman, which takes values as they are, quotes included.
- **Drop-ins** shows all that apply, in podman's order. Those that are also about other
  quadlets say so before one edits or removes them. New ones are only for this quadlet;
  those for all of a kind are the machine's defaults.
- Moving a quadlet takes along its own drop-ins and the env files only it uses. Deleting
  it offers to delete them too, and names them; the box starts unticked.

### 4.4 Resources

Kinds on the left, with counts and an amber mark where something needs attention;
the table in the middle; details on the right. All have machine, name and used by.

Built so far: Volumes, Ports, Secrets, Variables and Registries, at `/resources/secrets/nas/name`. With
room for more than the kinds, `/resources` shows the first one. Without much room, the
details take the place of the table. The filter goes by name, machine and what uses it.
A name that is needed but doesn't exist has a row too, and **Add** there asks only for the
value. A variable that a service may get from elsewhere, from its own `Environment=` or
an `EnvironmentFile=`, isn't said to be missing.

| Kind | Also shows | Actions |
|---|---|---|
| Volumes | Size, driver, quadlet, and its backups with date and size | Back up, restore, delete when unused |
| Networks | Subnet, driver, quadlet | Edit, delete when unused |
| Images | Registry, running version, size, major version notice; `.image` and `.build` quadlets | Check for a new build |
| Ports | Port in the container, protocol, where it comes from, clashes | Choose which container in a pod answers |
| Secrets | When it changed, and names that are needed but don't exist | Show, copy, replace, delete when unused |
| Variables | Value and which file sets it; read-only if set outside sooth | Change, delete when unused |
| Registries | Who is signed in, and whether the login survives a restart | Sign in, change login, sign out |

- Replacing a secret or variable offers to restart the containers that use it.
- A secret's value is fetched only when **Show** or **Copy** is pressed, is never in
  the event stream or an address, and is forgotten when the panel closes.
- Choosing the container for a pod port writes `ExposeHostPort=` to its quadlet, so
  it goes through review like any other edit. It opens there with the line added, and
  doesn't offer a restart: what runs stays the same. Without a choice, the ports that an
  image names decide, if the image is on the machine.
- A port that two quadlets want has one row, "Used twice". Two different addresses don't
  clash. A port that podman picks is called "Random".
- Below the table are the containers on their machine's network whose quadlet doesn't
  say which ports they use. **Say which** asks for one, and also ends in a review.
- Ports have no **Add**: they are opened in a quadlet.
- **Back up** and **Restore** first say which containers they stop. "Last backup" is
  the date of the newest file in the machine's backup folder; if that folder can't be
  read it says so, rather than "Never".
- **Restore** offers to back up what is in the volume first, which is ticked. Afterwards it
  names what uses the volume and isn't running, because only what was up is started again.
- The size of a volume is slow to work out, so it's asked for only when one is opened.
- Volumes without a name aren't listed. Deleting a volume isn't built yet.

### 4.5 New, Updates, Machines, Settings

- **New** (built: the first part, at `/apps/new` in the panel): kind, machine, folder
  and name; the editor with a starting template; an
  env file; and buttons that insert this machine's secrets, variables, volumes and
  networks. For a pod, which containers join it.
- **Updates:** decisions on top, each with release notes and **Review switch**,
  which offers a volume backup and shows the diff. Then a switch and **Run now** per
  machine, then a table of what each container follows and runs. Built:
  decisions, one for each image with all containers it's about, on any machine.
  **Review switch** is a dialog with the versions to choose from, a box to tick and a diff
  for each container, and one for each of their volumes, ticked, to back it up first. If
  the backup fails the tag stays. How far each one is
  stands at the top of the page, also after going to another page and back. A card for each machine with its switch, schedule, last run and what has a new
  image. **Update now** says first what restarts. If podman went back to an old image, the
  card says that it will try again each time. Below, the containers in four groups: those
  that stay on one version though there is a tag that moves on, those that could update by
  themselves, those that do, and others with the reason. **Follow** shows the series to
  choose from, and whether that tag is kept up to date. Like **Turn on** and **Turn off** it
  opens the quadlet as a review, so nothing is written without one. Each container says
  which version it runs. Those that update by themselves say if podman couldn't notice that
  a new version doesn't work, and **Wait for it** adds `Notify=healthy` if there is a check.
- **Machines:** the list on the left with "8 of 9 running". Built so far: the
  overview of each at `/machines/nas` with its connection, versions and health. With
  room for both, `/machines` shows the first one. **Add machine** is a dialog: the SSH
  address, the key to compare if it's unknown, what was found there, and a name. A
  machine that can't be reached can be added too. Trusting a key always takes its
  button, never Enter. Health says what to do if podman or lingering is missing;
  sooth can turn on lingering itself. **Defaults** (built) is a tab with the drop-ins that
  are for all quadlets of a kind, such as those in `container.d/`, or for those whose names
  begin alike. Each says who gets it, and who has another file of that name in its place.
  They win over what a quadlet says itself, which the page says too. They are edited like
  any drop-in. Then Sooth offers to restart all who get the change. For volumes and
  networks it says that only new ones do. New ones are for all of a kind. **Alerts**
  (built) is a tab that has the machine tell you by itself when something fails, through
  ntfy or a webhook. It shows the host they go to, but never the whole address or the
  token, so changing them means typing them anew. **Send a test** shows what `curl` says
  if it doesn't work. If something of it is missing or old, it says "Incomplete" and
  offers to set it up again. Their drop-ins aren't listed under Defaults. **Timers**
  (built) lists what systemd starts by the clock: when it last ran and how that went, when
  it runs next, and its schedule, in words if it's a usual one. What failed comes first,
  then what runs next. Those that come with the system are shown only if they're on.
  **Backups** (built) has the folder, how much room there is, and all backups, also those
  of volumes that are gone. Another folder can be chosen; what is in the old one stays
  there. **Git syncs** (built) has a card for each folder that comes from git: the commit it's
  at, when it last checked and when it does next, **Sync now**, **Change** and **Remove**. If
  something went wrong it says what, in git's or podman's own words, whether anything has
  changed, and whether it's tried again by itself. The form for a new one makes the key and
  shows what to give to the git server. Overview lists the folders that aren't up to date. In
  Apps, changes to what is in such a folder are commits: editing, moving, deleting and
  making a new one have a field for the message. The dialogs name the other machines that
  get the change too. What was changed on the machine itself
  is shown on the card, with **Commit** and **Discard**. **Sooth's login** is for pushing.
- **Settings** (built): one page. The theme and logging out are for this browser only. The
  password, how often registries are asked, and who commits are from count at once and are
  written to `config.toml`. The rest is only shown, and says that sooth has to be restarted
  after a change.

### 4.6 States every screen needs

| State | What is shown |
|---|---|
| Loading | The page frame at once; rows when the first snapshot arrives. No spinner under 300 ms |
| Nothing yet | One sentence and the button that adds the first one |
| No match | "Nothing matches" and a button to clear the filter |
| Machine offline | Rows stay, greyed, with "Last seen 10 min ago". Actions are off and say why. **Try again** if sooth can't tell when it's solved |
| Connection to sooth lost | A bar under the top bar. The page stays and reconnects by itself |
| Working | The button pressed shows progress; the rest of the page stays usable |
| Failed action | A notice where it happened, with podman's or systemd's own message |

## 5. Phone and keyboard

**Phone** (under 700 px): the six sections become a bar at the bottom. That fits down
to 360 px, but only just: no longer names, and no seventh section. Lists become
two-line rows with name and image on the left, memory and status on the right. The
panel becomes its own page with a back link. Resources starts with the list of kinds.
Everything touchable is at least 44 px. Between 700 and 1100 px the panel covers the
list instead of sitting beside it.

| Key | Does |
|---|---|
| Ctrl+K or Cmd+K | Jump to a container, resource, machine or action |
| Up, Down | Move through the list; the open panel follows. Down from the filter goes into the list |
| Enter | Open the panel, and once more to go into it |
| Esc | Close the menu, dialog or panel, in that order |
| `/` | Go to the filter |
| Ctrl+S or Cmd+S while editing | Review changes |

**Jump to** looks in names first, then in images, folders and machines, and lists the
best match first. Typing nothing shows the pages, machines and containers. An action has
to be asked for: `restart caddy`, or the beginning of it. It opens the container's panel,
which shows how it goes. A machine leads to its page.

Every control works by keyboard and shows a 2 px accent focus ring. Closing a panel
or dialog puts focus back where it was. Status changes are announced politely, and
only for failures and for actions the user started.

## 6. Code

```text
web/src/
  main.ts  App.svelte  TopBar.svelte  pages.ts  router.svelte.ts  status.ts  highlight.ts  diff.ts  log.ts
  api/         client.ts  events.ts  logs.ts  merge.ts  types.ts (generated from Rust)
  state/       machines.svelte.ts  session.svelte.ts  actions.svelte.ts  edit.svelte.ts
               usage.svelte.ts  screen.svelte.ts  clock.svelte.ts
  ui/          Button  Status  Badge  Notice  Table  Facts  Segmented  Tabs  Menu
               Dialog  Panel  CodeBox  Diff  Toast
  editor/      setup.ts  complete.ts  suggest.ts  keys.json (generated)  (loaded on first Edit)
  jump/        Jump.svelte  find.ts                         (Ctrl+K)
  pages/       overview/  apps/  resources/  new/  updates/  machines/  settings/
  styles/      tokens.css  base.css
```

- **Tokens** live in `tokens.css` as CSS variables, exposed to Tailwind through
  `@theme`. Dark mode changes the variables; components have no dark variants.
- **`ui/`** knows nothing about sooth. `pages/` may import `ui/`, never the other way.
- **Behaviour from Bits UI:** Dialog, DropdownMenu, Tabs, Switch, Checkbox, Tooltip
  and Command (for Ctrl+K). Tables, panel and layout are our own, and segmented
  controls are plain radio buttons.
- **Icons:** `@lucide/svelte`, imported one at a time.
- **Router:** about 100 lines of our own over the History API. The routes are few and
  fixed; add a library only if this grows.
- **One Resources page** driven by a description of each kind: columns, facts,
  actions. Not seven copies.
- **Read-only code is not CodeMirror.** A small highlighter shared with the diff
  draws it, so the editor (about 120 KB) loads only when someone presses Edit.

### State

- `machines` holds the copy of the server's model. Only the event stream writes to
  it. Lists, counts, notices and search results are `$derived` from it.
- An action does not change the page itself. The button shows progress until the
  event stream brings the new state, so the page never claims something systemd did
  not do.
- Filters, grouping, tab and open item live in the address, not in a store.
- `edit` holds the one unlocked file: its text, base hash and check result.
- Theme and column choices are kept in the browser.

### What this adds to the server

Beyond the API in the architecture plan:

- The model also holds volumes, networks, images, ports, secret *names*, variables,
  registry logins and timers, with who uses what worked out by `crates/quadlet`.
- On demand: volume and image sizes, backups, running version, activity, one secret's value.
- CPU and memory: only for visible rows, as in the architecture plan. Overview counts
  its bars as rows.

## 7. Limits and checks

The size limits are in section 6 of the architecture plan. Added here:

| Check | How |
|---|---|
| No hex colour outside `tokens.css` | Lint, every push |
| Contrast of the pairs in section 2.2 | Unit test reading `tokens.css`, both themes |
| Accessibility | axe on every screen, both themes, every pull request |
| Looks as intended | Playwright screenshots of each screen: light, dark, phone |
| Keyboard only | One test that finds a container, edits it, reviews and saves |
| No outside requests | Playwright fails on any request to another host |

## 8. Build order

These fit inside the phases of the architecture plan. Each step ends with something
usable.

| Phase | Frontend work |
|---|---|
| 1. Foundations | Tokens, fonts, `ui/`, top bar, router, event stream, connection states. A plain Apps list with live status |
| 2. Daily use | Full Apps list, side panel, lock, review and conflict, logs, New, Ctrl+K, phone layout. Overview with failures and memory |
| 3. Machines and host pages | Resources with all seven kinds, Machines, the amber notices, Settings |
| 4. Updates | Updates page, "available" badges, updates on Overview |
| 5. Git | Git syncs tab and dialog, commit in review, History, activity |
| 7. Release | Accessibility pass, README screenshots |

Start with one real screen, Apps with the panel, before finishing `ui/`. It uses
nearly every block, so it shows early whether they are right.

## 9. Not drawn yet

Settle these when they are built, or mock them up first if they turn out awkward:

- Choosing `local` instead of `registry` for automatic updates
- Offering to pull an image that isn't there yet, to find its ports
- Signing in, and setting the first password
- Settings on a phone
- Empty, loading and offline states

## 10. Open questions

None at the moment. The first round (accent, first page, field borders, memory bars,
collapsing folders, volume backups) is settled and written into the sections above.
Add new ones here as building raises them.
