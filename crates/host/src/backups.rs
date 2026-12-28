//! Copies of volumes, in a folder of the machine that has the volumes. Which there are is
//! only known from the files.

use std::collections::BTreeSet;
use std::time::Duration;

use quadlet::{ServiceName, UnitKind};

use crate::command::quote;
use crate::model::Snapshot;
use crate::systemd::{SETTLE, Systemd};
use crate::{Cmd, Error, Machine, Result, Transport};

const SCRIPT: &str = include_str!("backup.sh");
/// Only one of this name can run at a time.
const SERVICE: &str = "sooth-backup.service";

/// The folder with the backups of one machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backups {
    /// Its full path.
    pub folder: String,
    /// Why nobody knows which there are.
    pub problem: Option<String>,
    /// In bytes, on the disk that has the folder.
    pub free: Option<u64>,
    /// Whether one is being made or restored right now.
    pub running: bool,
    /// The newest first.
    pub files: Vec<Backup>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backup {
    pub file: String,
    pub volume: String,
    /// When it was finished, in seconds since 1970.
    pub at: u64,
    pub size: u64,
}

/// What it's doing now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Until this is over nothing has happened.
    Checking,
    /// Those that use the volumes.
    Stopping,
    /// This volume.
    Copying(String),
    Restoring(String),
    /// Those that were stopped.
    Starting,
}

/// What to do. `folder` is what someone has chosen, if anyone has.
#[derive(Debug, Clone)]
pub enum Job {
    BackUp { volumes: Vec<String> },
    Restore { file: String, first: bool },
}

/// Why it didn't work, and how things are now.
#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("{0}")]
    Other(#[from] Error),
    /// The volumes are as they were, and who was stopped is started again.
    #[error("{0}")]
    Refused(String),
    /// The volume was emptied, and nobody knows what is in it now. Those who use it stay
    /// stopped.
    #[error("{0}")]
    NotWhole(String),
    /// It's done, but not all are up again.
    #[error("{0}")]
    NotStarted(String),
    /// It goes on, but nobody hears about it.
    #[error("{0}")]
    Lost(Error),
}

/// `systemd-db-2026-12-27-143005.tar`
fn volume_of(file: &str) -> Option<&str> {
    const TIME: &str = "-0000-00-00-000000";
    let name = file.strip_suffix(".tar")?;
    let (volume, time) = name.split_at_checked(name.len().checked_sub(TIME.len())?)?;
    let fits = time.bytes().zip(TIME.bytes()).all(|(is, should)| {
        if should == b'0' {
            is.is_ascii_digit()
        } else {
            is == should
        }
    });
    (fits && is_volume_name(volume)).then_some(volume)
}

/// Podman's rule.
pub fn is_volume_name(name: &str) -> bool {
    let is_part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-');
    name.starts_with(|c: char| c.is_ascii_alphanumeric()) && name.chars().all(is_part)
}

/// Whether a file can be one of ours.
pub fn is_backup_name(file: &str) -> bool {
    volume_of(file).is_some()
}

/// Sets `$folder`. The argument is a full path, or empty.
const PRELUDE: &str = "folder=${1:-$HOME/sooth-backups}\n";

impl Transport {
    /// What is there. `folder` is a full path, or empty for the usual one.
    pub async fn backups(&self, folder: &str) -> Result<Backups> {
        let look = r#"
printf '%s\0' "$folder"
[ "$(systemctl --user is-active sooth-backup.service 2>/dev/null)" != active ] || printf yes
printf '\0'
if [ ! -e "$folder" ] && [ -z "$1" ]; then
  # It's made with the first backup.
  df --output=avail -B1 -- "$HOME" 2>/dev/null | tail -n1
  printf '\0\0'
  exit 0
fi
df --output=avail -B1 -- "$folder" 2>/dev/null | tail -n1
printf '\0'
if [ ! -d "$folder" ]; then printf 'there is no folder %s' "$folder"; printf '\0'; exit 0; fi
problem=$(ls -- "$folder" 2>&1 >/dev/null)
printf '%s\0' "$problem"
[ -n "$problem" ] || find -H "$folder" -mindepth 1 -maxdepth 1 -name '*.tar' -type f -printf '%T@\t%s\t%f\0' 2>/dev/null
exit 0
"#;
        let cmd = Cmd::script("looking at the backups", &format!("{PRELUDE}{look}")).arg(folder);
        let text = self.run(cmd).await?.text();
        read(&text).ok_or_else(|| Error::Unexpected {
            what: "looking at the backups".to_string(),
            detail: "it's cut off".to_string(),
        })
    }

    /// Makes sure that backups can be written to this folder, and makes it if only the
    /// folder itself is missing.
    pub async fn prepare_backups(&self, folder: &str) -> Result<()> {
        let prepare = r#"
umask 077
[ -d "$folder" ] || mkdir -- "$folder" || exit
probe=$(mktemp -- "$folder/.sooth-XXXXXX") && rm -f -- "$probe"
"#;
        let what = "looking at the folder";
        let cmd = Cmd::script(what, &format!("{PRELUDE}{prepare}")).arg(folder);
        self.run(cmd).await.map(|_| ())
    }

    pub async fn remove_backup(&self, folder: &str, file: &str) -> Result<()> {
        let remove = format!("{PRELUDE}exec rm -- \"$folder/$2\"");
        let cmd = Cmd::script("rm", &remove).arg(folder).arg(file);
        self.run(cmd).await.map(|_| ())
    }

    /// How much is in a volume, in bytes. This can take minutes. `None` for one with
    /// options, because that is only there while something uses it.
    pub async fn volume_size(&self, volume: &str) -> Result<Option<u64>> {
        let measure = r#"
[ "$(id -u)" = 0 ] || in='podman unshare'
at=$(podman volume inspect --format '{{.Mountpoint}} {{len .Options}}' -- "$1") || exit
[ "${at##* }" = 0 ] || exit 0
$in du -s --apparent-size -B1 -- "${at% *}"
"#;
        let cmd = Cmd::script("measuring the volume", measure).arg(volume);
        let text = self
            .run(cmd.timeout(Duration::from_secs(5 * 60)))
            .await?
            .text();
        let size = text.split_whitespace().next();
        Ok(size.and_then(|size| size.parse().ok()))
    }
}

impl Machine {
    /// Backs up volumes, or restores one. Who uses them is stopped meanwhile. Answers with
    /// the files it has made.
    ///
    /// The machine does all of it by itself: if the connection is lost, or this is dropped,
    /// it goes on and starts them again.
    pub async fn back_up(
        &self,
        folder: &str,
        job: &Job,
        say: impl Fn(Step),
    ) -> Result<Vec<String>, BackupError> {
        let cmd = command(&self.snapshot(), folder, job);
        let mut lines = self.transport()?.stream(cmd).await?;
        let (mut made, mut started) = (Vec::new(), Vec::new());
        let mut begun = false;
        let ended = loop {
            let line = match lines.next().await {
                Ok(Some(line)) => line,
                Ok(None) => break Ok(()),
                Err(why) => break Err(why),
            };
            begun = true;
            let (word, about) = line.split_once(' ').unwrap_or((&line, ""));
            match word {
                "checking" => say(Step::Checking),
                "stopping" => say(Step::Stopping),
                "copying" => say(Step::Copying(about.to_string())),
                "restoring" => say(Step::Restoring(about.to_string())),
                "starting" => say(Step::Starting),
                "made" => made.push(about.to_string()),
                "started" => started.extend(ServiceName::parse(about)),
                _ => {}
            }
        };
        match ended {
            Ok(()) => {}
            Err(Error::Failed {
                code: 3, message, ..
            }) => {
                return Err(BackupError::NotWhole(message));
            }
            Err(Error::Failed { message, .. }) => return Err(BackupError::Refused(message)),
            Err(why) if begun => return Err(BackupError::Lost(why)),
            Err(why) => return Err(why.into()),
        }
        if !started.is_empty() {
            let not_started = |why: String| BackupError::NotStarted(why);
            let systemd = self.systemd().map_err(|e| not_started(e.to_string()))?;
            let problem = systemd.not_well(&started).await;
            if let Some(problem) = problem.map_err(|e| not_started(e.to_string()))? {
                return Err(not_started(problem));
            }
        }
        Ok(made)
    }
}

impl Systemd {
    /// What is wrong with those that were just started, if anything is.
    async fn not_well(&self, services: &[ServiceName]) -> Result<Option<String>> {
        tokio::time::sleep(SETTLE).await;
        let mut problems = Vec::new();
        for service in services {
            if let Some(problem) = self.after_start(service).await? {
                problems.push(format!("{service}: {problem}"));
            }
        }
        Ok((!problems.is_empty()).then(|| problems.join("\n")))
    }
}

fn command(snapshot: &Snapshot, folder: &str, job: &Job) -> Cmd {
    let (volumes, file, first) = match job {
        Job::BackUp { volumes } => (volumes.join("\n"), "", ""),
        Job::Restore { file, first } => {
            let volume = volume_of(file).unwrap_or_default();
            let first = if *first { "yes" } else { "no" };
            (volume.to_string(), file.as_str(), first)
        }
    };
    let (users, ours) = services(snapshot, &volumes.lines().collect::<Vec<_>>());
    let args = [folder, file, first, &volumes, &users, &ours];
    let args: String = args.iter().map(|arg| format!(" {}", quote(arg))).collect();
    // Over standard input, because systemd would fill in every `$` in an argument.
    let script = format!(
        "exec systemd-run --user --quiet --collect --wait --pipe --unit={SERVICE} \
         --description='Sooth backs up or restores a volume' -- sh -s <<'SOOTH_BACKUP'\n\
         {{\n(\nset --{args}\n{SCRIPT}\n) </dev/null\nexit $?\n}}\nSOOTH_BACKUP\n"
    );
    Cmd::script("systemd-run", &script)
}

/// The services of the quadlets that use one of these volumes, and those of all, one on
/// each line.
fn services(snapshot: &Snapshot, volumes: &[&str]) -> (String, String) {
    let runs = |kind| matches!(kind, UnitKind::Container | UnitKind::Pod | UnitKind::Kube);
    let all = snapshot
        .units
        .values()
        .filter(|live| runs(live.unit.kind()));
    let (mut users, mut ours) = (BTreeSet::new(), BTreeSet::new());
    for live in all {
        if live.volumes.iter().any(|v| volumes.contains(&v.as_str())) {
            users.insert(live.service.as_str());
        }
        ours.insert(live.service.as_str());
    }
    let lines = |all: BTreeSet<&str>| all.into_iter().collect::<Vec<_>>().join("\n");
    (lines(users), lines(ours))
}

fn read(text: &str) -> Option<Backups> {
    let mut parts = text.split('\0');
    let folder = parts.next()?.to_string();
    let running = parts.next()? == "yes";
    let free = parts.next()?.trim().parse().ok();
    let problem = Some(parts.next()?.to_string()).filter(|problem| !problem.is_empty());
    let mut files: Vec<_> = parts
        .filter_map(|line| {
            let mut fields = line.splitn(3, '\t');
            let (at, size, file) = (fields.next()?, fields.next()?, fields.next()?);
            Some(Backup {
                volume: volume_of(file)?.to_string(),
                file: file.to_string(),
                at: at.split('.').next()?.parse().ok()?,
                size: size.parse().ok()?,
            })
        })
        .collect();
    files.sort_by(|a, b| (b.at, &b.file).cmp(&(a.at, &a.file)));
    Some(Backups {
        folder,
        problem,
        free,
        running,
        files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_says_which_volume() {
        assert_eq!(
            volume_of("systemd-db-2026-12-27-143005.tar"),
            Some("systemd-db")
        );
        assert_eq!(
            volume_of("a-2026-01-01-000000-2026-12-27-143005.tar"),
            Some("a-2026-01-01-000000")
        );
        for no in [
            "systemd-db.tar",
            "-2026-12-27-143005.tar",
            "a-2026-12-27-143005.tar.gz",
            "a-2026-12-27.tar",
            "../a-2026-12-27-143005.tar",
            "ü-2026-12-27-143005.tar",
            "ü026-12-27-143005.tar",
        ] {
            assert_eq!(volume_of(no), None, "{no}");
        }
    }

    #[test]
    fn what_is_there() {
        let text = "/b|yes| 100\n||2.5\t30\tx-2026-12-27-143005.tar|3.1\t9\tother.tar|5.0\t7\ty-2026-12-27-143006.tar|";
        let found = read(&text.replace('|', "\0")).unwrap();
        assert_eq!((found.free, found.running), (Some(100), true));
        let files = found.files.iter().map(|b| (&*b.volume, b.at, b.size));
        assert_eq!(files.collect::<Vec<_>>(), [("y", 5, 7), ("x", 2, 30)]);
        let gone = read("/b\0\0\0there is no folder /b\0").unwrap();
        assert_eq!(gone.problem.as_deref(), Some("there is no folder /b"));
        assert!(read("/b\0").is_none());
    }
}
