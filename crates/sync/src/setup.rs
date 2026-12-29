//! How sooth sets a sync up on a machine, and what it knows of one.
//!
//! A sync is two files: a quadlet for the container, and a timer that starts it.
//! They are the only list there is, so whatever the quadlet of a sync looks like,
//! it's one if it has the variables of [`Settings`](crate::Settings).

use std::fmt::Write;

use host::files::{FilePath, Files, Revision, WriteError};
use host::model::LiveUnit;
use host::syncs::{folder_of, is_or_is_in, value_in, variable};
use host::systemd::{Action, Active};
use host::timers::Timer;
use host::{ChangeError, Cmd, Error, Machine};
use quadlet::{EditError, FileName, FolderPath, QuadletFile, UnitKind};

use crate::record::{DISCARD, FAILURES, Record, STATE, State, Step};

/// `2` comes with the release.
pub const IMAGE: &str = "ghcr.io/razmag/sooth-sync:edge";

/// Where new ones go. Not in the folder they sync, or they could remove themselves.
const FOLDER: &str = "sooth";

const KEY: &str = "git-key";
const TOKEN: &str = "git-token";

#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    /// Nothing was changed.
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Taken(String),
    #[error("it's syncing right now. Wait until that's over")]
    Busy,
    /// It ran, and has left no word of what went wrong.
    #[error("{0}")]
    NotRun(String),
    #[error(transparent)]
    Change(#[from] ChangeError),
}

impl From<Error> for SetupError {
    fn from(e: Error) -> Self {
        ChangeError::from(WriteError::from(e)).into()
    }
}

impl From<WriteError> for SetupError {
    fn from(e: WriteError) -> Self {
        ChangeError::from(e).into()
    }
}

impl From<EditError> for SetupError {
    fn from(e: EditError) -> Self {
        Self::Invalid(e.to_string())
    }
}

type Result<T, E = SetupError> = std::result::Result<T, E>;

/// A file in the checkout, as somebody has left it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edited {
    Text(String),
    Gone,
    /// It isn't text, or it's too large.
    Other,
}

/// What can be changed about a sync.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setup {
    pub remote: String,
    pub branch: String,
    /// The folder in the repository. The whole of it if it's empty.
    pub path: String,
    /// The podman secret with the key, or for `https` with the token.
    pub secret: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Schedule {
    /// As it is.
    Keep,
    /// Only if someone asks for it.
    Never,
    /// As `OnCalendar=` takes it.
    Calendar(String),
}

impl Setup {
    /// The error says what's wrong with it.
    pub fn new(
        remote: &str,
        branch: &str,
        path: &str,
        secret: Option<&str>,
    ) -> Result<Self, SetupError> {
        let invalid = |why: &str| Err(SetupError::Invalid(why.to_string()));
        // All of this ends up between quotes, in a file and in a command.
        let odd = |c: char| c.is_control() || "\"'\\$`".contains(c);
        let (remote, branch) = (remote.trim(), branch.trim());
        let path = path.trim().trim_matches('/');
        let Some(by_ssh) = is_ssh(remote) else {
            return invalid(
                "the address has to look like https://example.com/me/files.git or \
                 git@example.com:me/files.git",
            );
        };
        if remote.contains(|c: char| odd(c) || c.is_whitespace()) {
            return invalid("the address can't have spaces, quotes, or any of \\ $ `");
        }
        if !by_ssh && login(remote).is_some_and(|login| login.contains(':')) {
            return invalid("leave the password out of the address, and give it as the token");
        }
        let odd_branch = |c: char| odd(c) || c.is_whitespace() || "~^:?*[".contains(c);
        if branch.is_empty() || branch.starts_with('-') || branch.contains(odd_branch) {
            return invalid("that can't be the name of a branch");
        }
        let path = if path == "." { "" } else { path };
        if FolderPath::parse(path).is_err() || path.contains(odd) {
            return invalid("the folder in the repository has to be a path such as machines/nas");
        }
        let secret = secret.filter(|name| !name.is_empty());
        if secret.is_none() && by_ssh {
            return invalid("an address for ssh needs a key");
        }
        if secret.is_some_and(|name| name.contains(|c: char| c == ',' || odd(c))) {
            return invalid("that can't be the name of a secret");
        }
        Ok(Self {
            remote: remote.to_string(),
            branch: branch.to_string(),
            path: path.to_string(),
            secret: secret.map(str::to_string),
        })
    }

    /// Changes a sync's quadlet to this, and nothing else in there.
    fn write_to(&self, file: &mut QuadletFile) -> Result<(), SetupError> {
        for (name, value) in [
            ("SYNC_REMOTE", &self.remote),
            ("SYNC_BRANCH", &self.branch),
            ("SYNC_PATH", &self.path),
        ] {
            set_variable(file, name, value)?;
        }
        let old = file.get_all("Container", "Secret");
        let old = old.into_iter().find(|line| secret_in(line).is_some());
        let old = old.map(str::to_string);
        let new = self.secret.as_deref().map(|name| {
            let target = match is_ssh(&self.remote) {
                Some(true) => KEY,
                _ => TOKEN,
            };
            format!("{name},type=mount,target={target}")
        });
        match (old, new) {
            (Some(old), Some(new)) => {
                file.replace("Container", "Secret", &old, &new)?;
            }
            (Some(old), None) => file.remove_value("Container", "Secret", &old)?,
            (None, Some(new)) => file.add("Container", "Secret", &new)?,
            (None, None) => {}
        }
        Ok(())
    }

    /// The quadlet of a new sync.
    fn quadlet(&self, folder: &FolderPath) -> Result<String, SetupError> {
        let text = format!(
            "\
# Made by sooth. Brings the folder {folder} up to date from git, also without sooth.
[Unit]
Description=Sync {folder} from git

[Container]
Image={IMAGE}
# The timer starts it fresh each time, and podman's own updates leave out
# containers that aren't running.
Pull=newer
Environment=SYNC_FOLDER={folder}
# The same paths inside as outside.
Environment=SYNC_QUADLETS=%E/containers/systemd
Environment=SYNC_STATE=%h/.local/state/sooth-sync
Volume=%E/containers/systemd:%E/containers/systemd
Volume=%h/.local/state/sooth-sync:%h/.local/state/sooth-sync
Environment=DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user-bus
Volume=%t/bus:/run/user-bus
UserNS=keep-id
SecurityLabelDisable=true

[Service]
Type=oneshot
ExecStartPre=mkdir -p %h/.local/state/sooth-sync
"
        );
        let mut file = QuadletFile::parse(&text);
        self.write_to(&mut file)?;
        Ok(file.to_string())
    }
}

/// Whether that address is for ssh. `None` if git in the container couldn't reach it.
pub fn is_ssh(remote: &str) -> Option<bool> {
    let is_host = |host: &str| !host.is_empty() && !host.starts_with(['-', '/']);
    for (start, by_ssh) in [("https://", false), ("http://", false), ("ssh://", true)] {
        if let Some(rest) = remote.strip_prefix(start) {
            return rest
                .split_once('/')
                .is_some_and(|(host, path)| is_host(host) && !path.is_empty())
                .then_some(by_ssh);
        }
    }
    let (host, path) = remote.split_once(':')?;
    let is_one = is_host(host) && !host.contains('/') && !path.is_empty();
    // `ext::` and the like run programs.
    (is_one && !path.starts_with(':') && !path.starts_with("//")).then_some(true)
}

/// What stands for a repository, whichever way one gets there. Two addresses with the
/// same are of the same one.
pub fn repository(remote: &str) -> String {
    let (host, path) = match remote.split_once("://") {
        Some((_, rest)) => rest.split_once('/').unwrap_or((rest, "")),
        None if is_ssh(remote).is_some() => remote.split_once(':').unwrap_or((remote, "")),
        None => return remote.to_string(),
    };
    let (_, host) = host.rsplit_once('@').unwrap_or(("", host));
    // Often another one for ssh than for https.
    let host = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    };
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    format!("{}/{path}", host.to_ascii_lowercase())
}

/// What is before the `@` of an address with `://`.
fn login(remote: &str) -> Option<&str> {
    let (_, rest) = remote.split_once("://")?;
    let host = rest.split('/').next()?;
    Some(host.rsplit_once('@')?.0)
}

fn set_variable(file: &mut QuadletFile, name: &str, value: &str) -> Result<(), SetupError> {
    let all = file.get_all("Container", "Environment");
    let old: Vec<_> = all.iter().map(|line| line.to_string()).collect();
    let place = old.iter().rfind(|line| value_in(line, name).is_some());
    if place.is_none() && old.iter().any(|line| line.contains(&format!("{name}="))) {
        let why = format!("{name} shares its line with others, so change it in the quadlet");
        return Err(SetupError::Invalid(why));
    }
    let new = format!("{name}={}", value.replace('%', "%%"));
    let new = match new.contains(' ') {
        true => format!("\"{new}\""),
        false => new,
    };
    match place {
        Some(place) if value.is_empty() => file.remove_value("Container", "Environment", place)?,
        Some(place) => {
            file.replace("Container", "Environment", place, &new)?;
        }
        None if value.is_empty() => {}
        None => file.add("Container", "Environment", &new)?,
    }
    Ok(())
}

/// The name of the secret, if it's the one for git.
fn secret_in(line: &str) -> Option<&str> {
    let mut parts = line.split(',').map(str::trim);
    let name = parts.next()?;
    let target = parts.find_map(|part| part.strip_prefix("target="))?;
    let target = target.rsplit('/').next()?;
    [KEY, TOKEN].contains(&target).then_some(name)
}

/// A sync that is on a machine.
#[derive(Debug, Clone)]
pub struct Found {
    /// Its quadlet.
    pub file: FileName,
    /// The folder in the quadlet folder that it brings up to date.
    pub folder: FolderPath,
    pub setup: Setup,
    /// `None` if there is none.
    pub timer: Option<Timer>,
    pub record: Record,
    pub state: State,
}

/// Defines `state`, which sets `$s` to the folder with the notes of a sync. The
/// arguments are its variable, and the folder it brings up to date.
const PRELUDE: &str = r#"
state() {
  case $1 in
    %h/*) s=$HOME/${1#%h/} ;;
    %S/*) s=${XDG_STATE_HOME:-$HOME/.local/state}/${1#%S/} ;;
    *) s=$1 ;;
  esac
  s=$s/$2
}
"#;

/// Everything about the syncs of a machine.
pub async fn read(machine: &Machine) -> Result<Vec<Found>, Error> {
    let snapshot = machine.snapshot();
    let syncs: Vec<_> = snapshot.syncs().collect();
    if syncs.is_empty() {
        machine.transport()?;
        return Ok(Vec::new());
    }
    let read = format!(
        r#"{PRELUDE}
while [ $# -gt 0 ]; do
  state "$1" "$2"
  cat -- "$s/{FAILURES}" 2>/dev/null; printf '\0'
  cat -- "$s/{STATE}" 2>/dev/null; printf '\0'
  shift 2
done
"#
    );
    let notes = syncs.iter().fold(
        Cmd::script("reading the syncs", &read),
        |cmd, (live, folder)| cmd.arg(state_variable(live)).arg(folder.as_str()),
    );
    let names = syncs.iter().map(|(live, _)| timer_name(live));
    let timers: Vec<_> = names.collect();
    let timers = timers.iter().map(|name| machine.one_timer(name));
    let (notes, timers) = tokio::try_join!(
        machine.transport()?.run(notes),
        futures_util::future::try_join_all(timers),
    )?;
    let notes = notes.text();
    let mut notes = notes.split('\0');
    let mut next = || notes.next().unwrap_or_default();
    let found = syncs
        .iter()
        .zip(timers)
        .map(|((live, folder), timer)| Found {
            file: live.unit.name.clone(),
            folder: folder.clone(),
            setup: setup_of(live),
            timer,
            record: serde_json::from_str(next()).unwrap_or_default(),
            state: serde_json::from_str(next()).unwrap_or_default(),
        });
    Ok(found.collect())
}

/// What a sync's quadlet says, without asking the machine.
pub fn setup_of(live: &LiveUnit) -> Setup {
    let value = |name| variable(&live.whole, name).unwrap_or_default();
    let secrets = live.whole.get_all("Secret");
    Setup {
        remote: value("SYNC_REMOTE"),
        branch: value("SYNC_BRANCH"),
        path: value("SYNC_PATH").trim_matches('/').to_string(),
        secret: secrets.into_iter().find_map(secret_in).map(str::to_string),
    }
}

fn state_variable(live: &LiveUnit) -> String {
    variable(&live.whole, "SYNC_STATE").unwrap_or_default()
}

fn timer_name(live: &LiveUnit) -> String {
    format!("{}.timer", live.service.base())
}

/// Sets up a new sync. It doesn't run yet, unless its timer finds it's time.
pub async fn add(
    machine: &Machine,
    folder: &FolderPath,
    setup: &Setup,
    schedule: &Schedule,
) -> Result<FileName, SetupError> {
    check_schedule(machine, schedule).await?;
    let stem = format!("{}-sync", folder.as_str().replace('/', "-"));
    let file = FileName::new(&stem, UnitKind::Container);
    let file = file.map_err(|e| SetupError::Invalid(e.to_string()))?;
    let snapshot = machine.snapshot();
    let taken = |what: String| Err(SetupError::Taken(what));
    let path = folder.as_str();
    if folder.is_root() || is_or_is_in(path, FOLDER) {
        let why = format!("the quadlets of syncs are in {FOLDER}, so it can't come from git");
        return Err(SetupError::Invalid(why));
    }
    if snapshot.units.contains_key(&file) {
        return taken(format!("there is already a {file}"));
    }
    let mut others = snapshot.syncs().map(|(_, other)| other);
    if let Some(other) =
        others.find(|other| is_or_is_in(path, other.as_str()) || is_or_is_in(other.as_str(), path))
    {
        return taken(format!("{other} comes from git already"));
    }
    // The checkout of an earlier sync is fine: this one goes on from there.
    let is_there = snapshot.folder.folders.contains(folder);
    if is_there && !snapshot.folder.empty.contains(folder) && !is_checkout(machine, folder).await? {
        return taken(format!(
            "there is already a folder {folder} with something in it"
        ));
    }
    let Some(place) = FilePath::parse(&format!("{FOLDER}/{file}")) else {
        return Err(SetupError::Invalid(format!("{file} can't be a file")));
    };
    machine.save(&place, &setup.quadlet(folder)?, None).await?;
    let timer = format!("{stem}.timer");
    set_schedule(machine, &timer, folder, schedule).await?;
    Ok(file)
}

/// Whether that folder is a link to what a sync has fetched.
async fn is_checkout(machine: &Machine, folder: &FolderPath) -> Result<bool> {
    let look = format!(
        r#"{PRELUDE}
state "$1" "$2"
to=$(readlink -- "${{XDG_CONFIG_HOME:-$HOME/.config}}/containers/systemd/$2") || exit 0
case $to in "$s"/*) echo yes ;; esac
"#
    );
    let look = Cmd::script("looking at the folder", &look);
    let look = look.arg("%h/.local/state/sooth-sync").arg(folder.as_str());
    let said = machine.transport()?.run(look).await?;
    Ok(!said.text().is_empty())
}

fn find(machine: &Machine, file: &FileName) -> Result<(LiveUnit, FolderPath), SetupError> {
    let snapshot = machine.snapshot();
    let live = snapshot.units.get(file);
    let found = live.and_then(|live| Some((LiveUnit::clone(live), folder_of(&live.whole)?)));
    found.ok_or_else(|| SetupError::Invalid(format!("{file} isn't a sync")))
}

/// Changes what a sync goes by. That counts from the next run on.
pub async fn change(
    machine: &Machine,
    file: &FileName,
    setup: &Setup,
    schedule: &Schedule,
) -> Result<(), SetupError> {
    check_schedule(machine, schedule).await?;
    let (live, folder) = find(machine, file)?;
    let old = live.unit.file.to_string();
    let mut new = live.unit.file.clone();
    setup.write_to(&mut new)?;
    let new = new.to_string();
    if new != old {
        let path = FilePath::of(&live.unit);
        machine.save(&path, &new, Some(&Revision::of(&old))).await?;
    }
    set_schedule(machine, &timer_name(&live), &folder, schedule).await
}

/// So that nothing is written if systemd wouldn't take it.
async fn check_schedule(machine: &Machine, schedule: &Schedule) -> Result<()> {
    if let Schedule::Calendar(at) = schedule {
        let check = ["systemd-analyze", "calendar", "--", at];
        machine.transport()?.run(Cmd::program(&check)).await?;
    }
    Ok(())
}

async fn set_schedule(
    machine: &Machine,
    timer: &str,
    folder: &FolderPath,
    schedule: &Schedule,
) -> Result<(), SetupError> {
    let transport = machine.transport()?;
    let at = match schedule {
        Schedule::Keep => return Ok(()),
        Schedule::Never => {
            let off = r#"
f=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/$1
[ -e "$f" ] || exit 0
systemctl --user disable --quiet --now -- "$1" && rm -f -- "$f" && systemctl --user daemon-reload
"#;
            let off = Cmd::script("turning off the timer", off).arg(timer);
            transport.run(off).await?;
            return Ok(());
        }
        Schedule::Calendar(at) => at,
    };
    let units = "printf %s \"${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user\"";
    let units = Cmd::script("looking for systemd's folder", units);
    let units = transport.run(units).await?.text();
    let files = Files::at(transport.clone(), &units);
    let Some(path) = FilePath::parse(timer) else {
        return Err(SetupError::Invalid(format!("{timer} can't be a file")));
    };
    let old = files.read(&path).await?;
    let new = timer_text(old.as_deref(), folder, at)?;
    if old.as_deref() != Some(&new) {
        let old = old.as_deref().map(Revision::of);
        files.write(&path, &new, old.as_ref()).await?;
    }
    // One that is on already goes by its new times only after this. The reload comes in
    // between, or systemd wouldn't know that the timer starts at boot.
    let on = r#"
systemctl --user enable --quiet -- "$1" && systemctl --user daemon-reload && systemctl --user restart -- "$1"
"#;
    let on = Cmd::script("turning on the timer", on).arg(timer);
    transport.run(on).await?;
    Ok(())
}

/// A new timer, or another time for the one that is there.
fn timer_text(old: Option<&str>, folder: &FolderPath, at: &str) -> Result<String, SetupError> {
    let mut text = String::new();
    if old.is_none() {
        // Not all at the same moment, and what was missed while the machine was
        // off comes when it's back.
        let _ = write!(
            text,
            "\
# Made by sooth. Starts the service of the same name.
[Unit]
Description=Sync {folder} from git

[Timer]
RandomizedDelaySec=30
Persistent=true

[Install]
WantedBy=timers.target
"
        );
    }
    let mut file = QuadletFile::parse(old.unwrap_or(&text));
    for key in [
        "OnCalendar",
        "OnBootSec",
        "OnUnitActiveSec",
        "OnUnitInactiveSec",
    ] {
        file.remove("Timer", key)?;
    }
    file.add("Timer", "OnCalendar", at)?;
    Ok(file.to_string())
}

/// Syncs now, also a commit that wasn't to be tried again. If it leaves word of what
/// went wrong, that is no error here: [`read`] has it.
pub async fn run(machine: &Machine, file: &FileName) -> Result<(), SetupError> {
    let (live, _) = find(machine, file)?;
    let now = async || {
        let all = read(machine).await?;
        let found = all.into_iter().find(|found| found.file == *file);
        Ok::<_, Error>(found.map(|found| found.record).unwrap_or_default())
    };
    // There the files are in place, and trying again wouldn't start anything.
    let is_known = |record: &Record| {
        let commit = record.commit.as_ref();
        commit.is_some_and(|failure| failure.step == Step::Start)
    };
    let systemd = machine.systemd()?;
    let state = systemd.state(&live.service).await?;
    if state.active != Active::Activating && !is_known(&now().await?) {
        forget(machine, &live, &[FAILURES]).await?;
    }
    let outcome = systemd.act(&live.service, Action::Start).await?;
    let Some(problem) = outcome.problem else {
        return Ok(());
    };
    let record = now().await?;
    if record.waiting.is_some() || record.commit.is_some() && !is_known(&record) {
        return Ok(());
    }
    Err(SetupError::NotRun(problem))
}

async fn one(machine: &Machine, file: &FileName) -> Result<Found, SetupError> {
    let mut all = read(machine).await?.into_iter();
    let found = all.find(|found| found.file == *file);
    found.ok_or_else(|| SetupError::Invalid(format!("{file} isn't a sync")))
}

/// Syncs with everything that was pushed before this. Gives what is known afterwards.
pub async fn run_anew(machine: &Machine, file: &FileName) -> Result<Found, SetupError> {
    let (live, _) = find(machine, file)?;
    let systemd = machine.systemd()?;
    if systemd.state(&live.service).await?.active == Active::Activating {
        // It may have asked the server before. How it ends doesn't matter.
        systemd.act(&live.service, Action::Start).await?;
    }
    run(machine, file).await?;
    one(machine, file).await
}

/// The largest file that is shown, as for quadlets.
const LARGEST: usize = 1024 * 1024;

/// These files of the repository as they are in the checkout.
pub async fn edited(
    machine: &Machine,
    file: &FileName,
    paths: &[String],
) -> Result<Vec<Edited>, SetupError> {
    let (live, folder) = find(machine, file)?;
    let look = format!(
        r#"{PRELUDE}
state "$1" "$2"
shift 2
for f; do
  f=$s/repo/$f
  if [ -L "$f" ]; then echo other
  elif [ -f "$f" ]; then
    size=$(wc -c < "$f") || exit 1
    if [ "$size" -gt {LARGEST} ]; then echo other; else echo $size; head -c $size -- "$f"; fi
  elif [ -e "$f" ]; then echo other
  else echo gone; fi
done
"#
    );
    let look = Cmd::script("reading what was changed", &look);
    let look = look.arg(state_variable(&live)).arg(folder.as_str());
    let look = paths.iter().fold(look, |cmd, path| cmd.arg(path));
    let said = machine.transport()?.run(look).await?.stdout;
    let files = files_in(&said).filter(|files| files.len() == paths.len());
    files.ok_or_else(|| SetupError::NotRun("the files changed while they were read".to_string()))
}

/// Each begins with a line that says what comes: its size, or why there is none.
fn files_in(mut said: &[u8]) -> Option<Vec<Edited>> {
    let mut files = Vec::new();
    while !said.is_empty() {
        let end = said.iter().position(|b| *b == b'\n')?;
        let what = std::str::from_utf8(&said[..end]).ok()?.trim();
        said = &said[end + 1..];
        files.push(match what {
            "gone" => Edited::Gone,
            "other" => Edited::Other,
            size => {
                let (text, rest) = said.split_at_checked(size.parse().ok()?)?;
                said = rest;
                let text = String::from_utf8(text.to_vec());
                text.map_or(Edited::Other, Edited::Text)
            }
        });
    }
    Some(files)
}

/// Has the next run put these files back as they were committed. What was changed goes
/// to git's stash on the machine.
pub async fn discard(
    machine: &Machine,
    file: &FileName,
    paths: &[String],
) -> Result<(), SetupError> {
    let (live, folder) = find(machine, file)?;
    let write = format!(
        "{PRELUDE}\nstate \"$1\" \"$2\"\nprintf %s \"$3\" > \"$s/{DISCARD}.new\" && \
         mv -- \"$s/{DISCARD}.new\" \"$s/{DISCARD}\""
    );
    let write = Cmd::script("asking to discard the changes", &write);
    let write = write.arg(state_variable(&live)).arg(folder.as_str());
    let paths = serde_json::json!(paths).to_string();
    machine.transport()?.run(write.arg(paths)).await?;
    Ok(())
}

async fn forget(machine: &Machine, live: &LiveUnit, notes: &[&str]) -> Result<()> {
    let Some(folder) = folder_of(&live.whole) else {
        return Ok(());
    };
    let forget = format!(
        "{PRELUDE}\nstate \"$1\" \"$2\"\nshift 2\nfor f; do rm -f -- \"$s/$f\" || exit 1; done"
    );
    let forget = Cmd::script("removing the notes of the sync", &forget);
    let forget = forget.arg(state_variable(live)).arg(folder.as_str());
    let forget = notes.iter().fold(forget, |cmd, name| cmd.arg(*name));
    machine.transport()?.run(forget).await?;
    Ok(())
}

/// Removes a sync, with the drop-ins that go `along`. What it has fetched stays, as
/// containers can have data in there. If `containers` says so, those of its folder
/// are stopped, and the folder goes from the quadlets.
pub async fn remove(
    machine: &Machine,
    file: &FileName,
    along: &[FilePath],
    containers: bool,
) -> Result<(), SetupError> {
    let (live, folder) = find(machine, file)?;
    let state = machine.systemd()?.state(&live.service).await?;
    if matches!(state.active, Active::Activating | Active::Active) {
        // It would leave something half done.
        return Err(SetupError::Busy);
    }
    set_schedule(machine, &timer_name(&live), &folder, &Schedule::Never).await?;
    let revision = Revision::of(&live.unit.file.to_string());
    machine.remove(&live, &revision, along).await?;
    forget(machine, &live, &[FAILURES, STATE, DISCARD]).await?;
    if containers {
        let snapshot = machine.snapshot();
        let all = snapshot.units.values().map(|live| &**live);
        let inside = all.filter(|live| is_or_is_in(live.unit.folder.as_str(), folder.as_str()));
        machine.stop_all(&inside.collect::<Vec<_>>()).await?;
        if is_checkout(machine, &folder).await? {
            machine.remove_folder(&folder).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use quadlet::Unit;

    use super::*;
    use crate::Settings;

    fn setup(remote: &str, path: &str, secret: Option<&str>) -> Setup {
        Setup::new(remote, "main", path, secret).unwrap()
    }

    #[test]
    fn the_same_repository() {
        for remote in [
            "https://git.example.org/me/files.git",
            "http://me@Git.example.org:3000/me/files/",
            "git@git.example.org:me/files.git",
            "git.example.org:/me/files",
            "ssh://git@git.example.org:2222/me/files.git",
        ] {
            assert_eq!(repository(remote), "git.example.org/me/files", "{remote}");
        }
        assert_eq!(repository("/srv/files.git"), "/srv/files.git");
        assert_ne!(
            repository("https://a.example/b"),
            repository("https://a.example/c")
        );
    }

    #[test]
    fn edited_files() {
        let said = b"3\na\nb0\ngone\nother\n2\n\xff\xfe";
        let text = |text: &str| Edited::Text(text.to_string());
        let files = [text("a\nb"), text(""), Edited::Gone, Edited::Other];
        let mut files = files.to_vec();
        files.push(Edited::Other);
        assert_eq!(files_in(said), Some(files));
        assert_eq!(files_in(b"5\nabc"), None);
        assert_eq!(files_in(b""), Some(Vec::new()));
    }

    /// As the program in the container would see it.
    fn settings(text: &str) -> Settings {
        let unit = Unit {
            name: FileName::parse("media-sync.container").unwrap(),
            folder: FolderPath::default(),
            file: QuadletFile::parse(text),
        };
        assert_eq!(folder_of(&unit).unwrap().as_str(), "apps/media");
        Settings::from_variables(|name| {
            let value = variable(&unit, name)?;
            Some(
                value
                    .replace("%h", "/home/me")
                    .replace("%E", "/home/me/.config"),
            )
        })
        .unwrap()
    }

    #[test]
    fn what_the_program_gets() {
        let folder = FolderPath::new("apps/media").unwrap();
        let by_ssh = setup("git@example.com:me/a.git", "/machines/my nas/", Some("k"));
        let text = by_ssh.quadlet(&folder).unwrap();
        assert!(
            text.contains("\nSecret=k,type=mount,target=git-key\n"),
            "{text}"
        );
        let got = settings(&text);
        assert_eq!(got.remote, "git@example.com:me/a.git");
        assert_eq!(got.path.as_str(), "machines/my nas");
        assert_eq!(got.branch, "main");
        assert_eq!(
            got.state.to_string_lossy(),
            "/home/me/.local/state/sooth-sync"
        );

        // A change leaves everything else as it was.
        let mut file = QuadletFile::parse(&text.replace("Pull=newer", "Pull=never # mine"));
        let by_https = setup("https://example.com/a%20b.git", "", Some("t"));
        by_https.write_to(&mut file).unwrap();
        let text = file.to_string();
        assert!(text.contains("Pull=never # mine"));
        assert!(text.contains("\nSecret=t,type=mount,target=git-token\n"));
        assert!(!text.contains("git-key") && !text.contains("SYNC_PATH"));
        let got = settings(&text);
        assert_eq!(got.remote, "https://example.com/a%20b.git");
        assert!(got.path.is_root());
        let public = setup("https://example.com/a.git", "x", None);
        public.write_to(&mut file).unwrap();
        assert!(!file.to_string().contains("Secret="));
        assert_eq!(settings(&file.to_string()).path.as_str(), "x");

        let mut shared = QuadletFile::parse(
            "[Container]\nEnvironment=SYNC_REMOTE=https://a.example/b SYNC_BRANCH=main\n",
        );
        assert!(public.write_to(&mut shared).is_err());
    }

    #[test]
    fn what_is_refused() {
        let new = |remote, secret| Setup::new(remote, "main", "", secret);
        for good in [
            "https://example.com/a",
            "http://192.0.2.1:3000/me/a.git",
            "https://me@example.com/a",
        ] {
            assert!(new(good, None).is_ok(), "{good}");
        }
        for good in ["ssh://git@example.com:22/a", "example.com:a"] {
            assert!(new(good, Some("k")).is_ok(), "{good}");
            assert!(new(good, None).is_err(), "{good}");
        }
        for bad in [
            "",
            "example.com/a",
            "/srv/a.git",
            "file:///srv/a.git",
            "https://example.com",
            "https:///a",
            "-oProxyCommand=x:a",
            "ssh://-oProxyCommand=x/a",
            "ext::sh",
            "https://me:secret@example.com/a",
            "https://example.com/a b",
            "https://example.com/$(id)",
        ] {
            assert!(new(bad, Some("k")).is_err(), "{bad}");
        }
        for (branch, path) in [
            ("-f", ""),
            ("a b", ""),
            ("", ""),
            ("main", "../x"),
            ("main", "a\"b"),
        ] {
            assert!(Setup::new("https://a.example/b", branch, path, None).is_err());
        }
        assert!(new("https://a.example/b", Some("a,b")).is_err());
    }

    #[test]
    fn when_it_runs() {
        let folder = FolderPath::new("media").unwrap();
        let new = timer_text(None, &folder, "*:0/5").unwrap();
        assert!(new.contains("Persistent=true\nOnCalendar=*:0/5\n"), "{new}");
        let mine = new.replace("RandomizedDelaySec=30", "OnBootSec=1min # mine\n# hm");
        let changed = timer_text(Some(&mine), &folder, "daily").unwrap();
        assert!(changed.contains("# hm\nPersistent=true\n"), "{changed}");
        assert!(changed.contains("OnCalendar=daily\n"));
        assert!(!changed.contains("*:0/5") && !changed.contains("OnBootSec"));
    }

    #[test]
    fn which_secret() {
        assert_eq!(secret_in("k,type=mount,target=git-key"), Some("k"));
        assert_eq!(secret_in("k, target=/run/secrets/git-token"), Some("k"));
        assert_eq!(secret_in("k"), None);
        assert_eq!(secret_in("k,type=env,target=OTHER"), None);
    }
}
