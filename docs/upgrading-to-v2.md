# Upgrading from sooth 1 to sooth 2

Sooth 2 is a rewrite. Your quadlets, containers, volumes, secrets, registry logins and
password stay as they are, and everything that runs keeps running during the upgrade. You
can also [go back](#going-back).

| What changes | Who it's for |
|---|---|
| [Folders from git](#git-syncs) aren't updated any more until you set them up again | You use **Git Sync** |
| [Ports you told sooth about](#ports) aren't shown until your quadlets say so | You have assigned a port to a container, or entered one under **Host network**, on the **Ports** page |
| [The GitHub token](#github-token) isn't used any more | You have one in **Settings** |
| [New image versions](#image-updates) can be installed by podman | You use tags such as `nginx:1.27.3` |
| [Pages have moved](#where-things-are-now) | Everyone |
| [Some settings](#configtoml) are ignored | You have changed `config.toml` or **Settings** |

Plan about 5 minutes, and 5 more for each folder from git.

## Before you begin

**1. Check the versions.** Sooth 2 needs Podman 5.4 and systemd 257, or newer. Debian 13 has
both.

```bash
podman --version
```

```bash
systemctl --version | head -1
```

With older ones, stay on sooth 1 until you have upgraded the system.

**2. Stop sooth 1 from updating itself.** Under **Settings**, **Updates**, choose **Off**. Sooth 1
can't install sooth 2 by itself. Once sooth 2 is out, versions up to 1.1.1 only show an error
there: *no release found with an asset for target*.

**3. Copy sooth's settings**, in case you want to go back:

```bash
cp -a ~/.config/sooth ~/sooth-1-settings
```

## Upgrade

Run the installer, the same one as for any update:

```bash
curl -fsSL https://raw.githubusercontent.com/RazMag/sooth/main/install.sh | sh
```

It finds sooth 1 and asks before it changes anything. In a script, where nobody can answer, it
stops instead. This allows it there:

```bash
curl -fsSL https://raw.githubusercontent.com/RazMag/sooth/main/install.sh | sh -s -- --upgrade-to-v2
```

Then open sooth at the same address as before and log in with the same password. **Overview**
lists what sooth 1 did and sooth 2 doesn't do yet: folders from git, and ports. Each is gone
from there once you have set it up again.

If you have built sooth yourself, build `sooth2` instead and start that:

```bash
(cd web && npm ci && npm run build) && cargo build --release -p server
```

## Git syncs

*For you if you use Git Sync.* Do this before you go on with the ports.

| | Sooth 1 | Sooth 2 |
|---|---|---|
| Who fetches | Sooth, while it runs | The machine itself: a small container, started by a timer. It works without sooth |
| Where it's set up | `[[git_syncs]]` in `config.toml` | `media-sync.container` in the folder `sooth` of your quadlets, and `media-sync.timer` in `~/.config/systemd/user` |
| How it logs in | As you do: your SSH keys, `~/.ssh/config` | With a key or a token of its own for each folder, kept as a podman secret |
| Where the files are | In the folder itself | In `~/.local/state/sooth-sync/media/repo`. The folder is a link to it |
| A commit podman can't use | Its services disappear | Nothing changes, and sooth shows why |

Until you do this the containers go on running, but nothing new comes from git.

These steps are for a folder called `media`. Repeat them for each. If yours is in another folder,
such as `infra/db`, write that everywhere instead of `media`.

**1. Note the repository and the branch.** They are in the settings file:

```bash
grep -A5 'git_syncs' ~/.config/sooth/config.toml
```

**2. Move the folder** to where sooth 2 expects it. Files that aren't in git, such as env files
and data, move with it, and so does what you have changed and not committed.

```bash
mkdir -p ~/.local/state/sooth-sync/media
```

```bash
mv ~/.config/containers/systemd/media ~/.local/state/sooth-sync/media/repo
```

The containers go on running. Don't restart them, or the machine, before step 4 is done: their
quadlets are missing until then. If your `~/.config` and `~/.local` are on different disks and
the containers keep data in the folder, stop them before you move it.

**3. Add the folder.** In sooth, open **Machines**, choose the machine, then **Git syncs**, and
press **Add a folder from git**:

- **Folder**: `media`, the same as before.
- **Repository** and **Branch**: those from step 1. The address has to work on its own, because
  the container doesn't read `~/.ssh/config`. If it starts with a name you have made up there,
  write what the name stands for:

  | In `~/.ssh/config` | Before | After |
  |---|---|---|
  | `Host gitbox`, `HostName git.example.org`, `User git`, `Port 2222` | `gitbox:me/media.git` | `ssh://git@git.example.org:2222/me/media.git` |

- **Folder in the repository**: leave it empty. Sooth 1 always used all of it.
- **Key**, for an address with SSH: press **Make a key**, and give the public key that is shown to
  your git server, as a key that can read this repository. On GitHub that is in the repository
  under **Settings**, **Deploy keys**.
- **Token**, for an address with `https://`: only if the repository is private. Type a name for the
  token, such as `media-sync-token`, and then the token itself.

**4. Press "Add and sync".** When it says that the folder is up to date, it's done. Containers that
are running aren't restarted, unless there was something new for them.

If it says **Something on the machine is in the way**, there were changes that nobody had
committed. Sooth shows them below: **Commit** them, or **Discard** them.

**5. Delete the old entry**, the lines from `[[git_syncs]]` to the next `[`, from
`~/.config/sooth/config.toml`. Nothing reads them any more, but if you go back to sooth 1, it
would begin to update the folder too.

**You don't want it from git any more?** Then skip all of this. The folder stays as an ordinary one
that you can edit in sooth. Do only step 5, and the notice on **Overview** goes away.

### Changing files in these folders

You can now edit them in sooth. A change becomes a commit, so sooth needs to be allowed to push:
see [GitHub token](#github-token).

## Ports

*For you if you have assigned ports on the Ports page of sooth 1.* Sooth 1 kept that in a file of its
own, `.sooth/port-notes.toml` in your quadlet folder. In sooth 2 it's in the quadlets, as
`ExposeHostPort=`. Podman does nothing with that line, so no container runs any differently.

Many need nothing: if an image says itself which ports it uses, sooth 2 knows. **Overview** lists
only the others.

**In sooth:** press **Review change** next to each port, and then **Save**. If the container is in a
folder from git, it becomes a commit. Set up the [git sync](#git-syncs) first.

**Or by hand:**

A container that answers on a port of its pod:

```toml
# Before: .sooth/port-notes.toml
["web.container"]
serves = ["80/tcp"]
```

```ini
# After: web.container
[Container]
Pod=app.pod
ExposeHostPort=80
```

A container on the network of the machine:

```toml
# Before: .sooth/port-notes.toml
["dns.container"]
host = ["53/udp", "8000-8010/tcp"]
```

```ini
# After: dns.container
[Container]
Network=host
ExposeHostPort=53/udp
ExposeHostPort=8000-8010
```

When **Overview** doesn't list any more, or you don't need the rest, you can delete the old file:

```bash
rm ~/.config/containers/systemd/.sooth/port-notes.toml
```

You can always see and change who answers under **Resources**, **Ports**.

## GitHub token

*For you if you have set a GitHub access token in Settings.* Sooth 1 used one token for all private
repositories on GitHub. Sooth 2 doesn't read it. There are two logins now, and each is for one
repository:

- **To fetch**: the token or key you give when you add the [git sync](#git-syncs). It only has to
  read.
- **To push** what you change in sooth: open **Machines**, the machine, **Git syncs**, and press
  **Sooth's login** at the folder. Without one, sooth pushes as you do in a terminal, with your own
  SSH keys. You need this only if you want to edit these files in sooth.

Then delete the line `github_token` from `~/.config/sooth/config.toml`, and the token on GitHub if
nothing else uses it.

## Image updates

*For you if you use tags with a full version, such as `nginx:1.27.3`.* Nothing has to be done: such
a container stays on its version, and sooth still tells you about newer ones, now on the page
**Updates**.

But podman can do the small updates by itself. It goes back to the old image if the new one doesn't
start. For that a container needs a tag that moves, such as `1.27`, and `AutoUpdate=registry`:

```ini
# Before
Image=docker.io/library/nginx:1.27.3
```

```ini
# After
Image=docker.io/library/nginx:1.27
AutoUpdate=registry
```

**1.** On **Updates**, under **Stay on one version**, press **Follow** for each container you want
this for. You see the change before it's saved.

**2.** At the top of the page, press **Turn on** at the machine. Podman then looks for new images
by its timer, `podman-auto-update.timer`. It's off unless someone has turned it on, also if your
quadlets had `AutoUpdate=registry` already.

## Where things are now

| In sooth 1 | In sooth 2 |
|---|---|
| **Services**, **All units** | **Apps**. Choose what it lists at the top |
| **Volumes** | **Resources**, **Volumes**, now with backups |
| **Networks**, **Images** | **Apps**: choose the kind at the top |
| **Ports** | **Resources**, **Ports** |
| **Environment** | **Resources**, **Variables** |
| **Secrets** | **Resources**, **Secrets** |
| **Registries** | **Resources**, **Registries** |
| **Git Sync** | **Machines**, the machine, **Git syncs** |
| Check for a new image, in the menu of a row | **Updates** |
| **Enable** and **Disable** | **Start at boot** and **Don't start at boot** in the ⋯ menu. You see the change to the file before it's saved |
| Groups, and dragging a row into one | Folders. **Move** is in the ⋯ menu |
| The Pods and Directories layouts | **By pod** and **By folder** at the top of **Apps** |
| The variables below the editor of a container | The tab **Env file**. New files are next to the quadlet. Those in `env/` go on working where they are |
| **Restart Sooth now** | `systemctl --user restart sooth` |

Ctrl+K finds any container, page or resource.

**Several machines, each with a sooth 1?** One sooth 2 is enough: under **Machines**, add the others.
It reaches them over SSH, and nothing is installed there. Do the steps for git and ports for each
of them, and then remove sooth 1 there:

```bash
curl -fsSL https://raw.githubusercontent.com/RazMag/sooth/main/install.sh | sh -s -- --uninstall
```

**Overview** lists the ports of the other machines too, but their git syncs only the sooth 1 there
knows. Note those before you remove it.

## config.toml

Sooth 2 reads the same file, `~/.config/sooth/config.toml`, and the same `SOOTH_` variables. It
leaves what it doesn't know in there.

| Setting | In sooth 2 |
|---|---|
| `bind_addr`, `auth_password_hash`, `cookie_secure`, `session_idle_timeout_secs` | Unchanged |
| `quadlet_dir` | Unchanged, for the machine sooth runs on |
| `log_filter` | Same form, other names: `sooth=debug` becomes `server=debug` |
| `image_tags` | Only `poll_interval_secs`: how old an answer of a registry may be before sooth asks again. At least an hour, and 6 hours if it isn't set. `enabled` is ignored |
| `git_syncs` | Ignored: see [Git syncs](#git-syncs) |
| `github_token` | Ignored: see [GitHub token](#github-token) |
| `self_update` | Ignored. Run the installer again to update |

New: `[git]` with a `name` and an `email`, for the commits sooth makes. Without it they are
git's own. This, the password and `poll_interval_secs` can be changed under **Settings**. The rest
only in the file.

If you have installed sooth with `install.sh`, the password is in `~/.config/sooth/sooth.env`, which
wins over `config.toml`. To change it, run the installer with `--reset-password`.

New: other machines, reached over SSH. Add them under **Machines**, or here:

```toml
[[machines]]
name = "nas"
ssh = "me@nas"
```

- `name` is lowercase letters, digits and `-`. `local` is taken: it's the machine sooth
  runs on.
- `ssh` is what you would type after `ssh`. Ports, keys and jump hosts belong in
  `~/.ssh/config`.

## Going back

Your quadlets, and what you have changed in them, are fine for sooth 1 too.

**1. Folders from git.** Skip this if you have none. Sooth 1 doesn't show a folder that is a link, so
move it back. For one called `media`:

In sooth 2, open **Machines**, the machine, **Git syncs**, and press **Remove**. Leave the box
**Stop its quadlets and take the folder away** empty. Then:

```bash
rm ~/.config/containers/systemd/media
```

```bash
mv ~/.local/state/sooth-sync/media/repo ~/.config/containers/systemd/media
```

The containers go on running. As before, don't restart them between these two.

**2. Sooth's settings.** Put the copy back that you made before the upgrade. That also has
your git syncs, as they were:

```bash
mv ~/.config/sooth ~/sooth-2-settings
```

```bash
cp -a ~/sooth-1-settings ~/.config/sooth
```

**3. Install the last sooth 1:**

```bash
curl -fsSL https://raw.githubusercontent.com/RazMag/sooth/main/install.sh | sh -s -- --version v1.1.1
```

Ports you had entered are there again, unless you have deleted `.sooth/port-notes.toml`.
