//! Running scripts on a machine from inside a container.
//!
//! The container has the user's bus and a folder that the machine sees too. So
//! systemd runs the script, as a service that is gone afterwards, and what it
//! reads and says goes through files in that folder.

use std::fs::{self, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::command::own;
use crate::systemd::Systemd;
use crate::{Cmd, Error, Output, Result};

#[derive(Debug)]
pub struct Outside {
    systemd: Systemd,
    folder: PathBuf,
    runs: AtomicU32,
}

/// Tells runs apart that are of the same instant.
fn stamp() -> u128 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| now.as_nanos())
}

fn failed(source: io::Error) -> Error {
    Error::Spawn {
        program: "sh",
        source,
    }
}

impl Outside {
    /// Empties the folder: something can be left if the last run was ended.
    pub(crate) fn new(systemd: Systemd, folder: PathBuf) -> Result<Self> {
        match fs::remove_dir_all(&folder) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(failed(e)),
            _ => {}
        }
        Ok(Self {
            systemd,
            folder,
            runs: AtomicU32::new(0),
        })
    }

    pub(crate) async fn output(&self, cmd: Cmd) -> Result<Output> {
        let run = self.runs.fetch_add(1, Ordering::Relaxed);
        let name = format!("sooth-run-{:x}-{run}", stamp());
        let folder = self.folder.join(&name);
        let out = self.run(&name, &folder, &cmd).await;
        // A run that was given up may still write there. The next start removes it.
        let _ = fs::remove_dir_all(&folder);
        out
    }

    async fn run(&self, name: &str, folder: &Path, cmd: &Cmd) -> Result<Output> {
        let mut only_ours = fs::DirBuilder::new();
        let made = only_ours.recursive(true).mode(0o700).create(folder);
        made.map_err(failed)?;
        let script = folder.join("in");
        fs::write(&script, cmd.text()).map_err(failed)?;
        fs::set_permissions(&script, Permissions::from_mode(0o600)).map_err(failed)?;

        // The exit code is one of the files, so systemd never has a failure to show.
        let run = r#"cd -- "$1" && sh -s <in >out 2>err; echo $? >code"#;
        let path = folder.to_string_lossy();
        let service = format!("{name}.service");
        let argv = ["/bin/sh", "-c", run, "sh", &path];
        let started = Instant::now();
        self.systemd
            .run_service(&service, &cmd.what, &argv, cmd.timeout)
            .await?;
        let read = |name: &str| fs::read(folder.join(name));
        let code = read("code").ok();
        let code = code.and_then(|code| String::from_utf8(code).ok()?.trim().parse().ok());
        if code.is_none() && started.elapsed() >= cmd.timeout {
            return Err(Error::Timeout {
                what: cmd.what.clone(),
                after: cmd.timeout,
            });
        }
        let stderr = read("err").unwrap_or_default();
        Ok(Output {
            // Somebody stopped the service.
            code: code.unwrap_or(254),
            stdout: read("out").map_err(failed)?,
            stderr: own(&String::from_utf8_lossy(&stderr)).to_string(),
        })
    }
}
