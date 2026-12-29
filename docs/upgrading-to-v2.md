# Upgrading from v1 to v2

> **Not finished.** v2 isn't released. This grows with it, so that nothing has to be
> remembered at the end.

## config.toml

v2 reads the same file, `~/.config/sooth/config.toml`, and the same `SOOTH_` variables.
You keep your password.

| Setting | In v2 |
|---|---|
| `bind_addr`, `auth_password_hash`, `cookie_secure`, `session_idle_timeout_secs` | Unchanged |
| `log_filter` | Same form, other names: `sooth=debug` becomes `server=debug` |
| `quadlet_dir` | Unchanged, for the machine sooth runs on |
| `image_tags` | Only `poll_interval_secs`: how old an answer of a registry may be before v2 asks again. At least an hour, and 6 hours if it isn't set. `enabled` is ignored |
| `git_syncs`, `self_update`, `github_token` | Ignored for now |

New: `[git]` with a `name` and an `email`, for the commits sooth makes. Without it they are
git's own. This, the password and `poll_interval_secs` can be changed under **Settings**.

New: other machines, reached over SSH. Nothing is installed on them.

```toml
[[machines]]
name = "nas"
ssh = "me@nas"
```

- `name` is lowercase letters, digits and `-`. `local` is taken: it's the machine sooth
  runs on.
- `ssh` is what you would type after `ssh`. Ports, keys and jump hosts belong in
  `~/.ssh/config`.
- Connect once by hand first. sooth never accepts an unknown host key by itself, and
  can't type a password for you.
