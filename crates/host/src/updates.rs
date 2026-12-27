//! New images for containers. Podman fetches them itself (`podman auto-update`, from
//! a timer of its own); this looks at what it did and would do, and asks registries
//! which tags there are.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use quadlet::ServiceName;
use quadlet::image::ImageRef;
use serde::Deserialize;

use crate::journal::LogLine;
use crate::systemd::Active;
use crate::timers::Timer;
use crate::{Cmd, Error, Machine, Result, Transport};

const TIMER: &str = "podman-auto-update.timer";
const SERVICE: &str = "podman-auto-update.service";

/// What podman did with a container, or would do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Done {
    /// There was nothing new.
    Nothing,
    /// There is a new image, and it isn't used yet.
    Waiting,
    Updated,
    /// The new image didn't start, so the old one runs again. It is tried anew at
    /// every run.
    RolledBack,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    /// That of the container, or of its pod if that is what podman restarts.
    pub service: String,
    pub image: String,
    pub done: Done,
}

/// One run, or a look at what one would do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Updates {
    /// Only the containers that were up and have `AutoUpdate=`.
    pub all: Vec<Update>,
    /// Podman's own words. The others may have worked nevertheless.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastRun {
    /// When it was done, in microseconds since 1970.
    pub at: u64,
    pub updates: Updates,
}

/// The image a container has now. That can be an older one than its tag stands for, and
/// another than its quadlet asks for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunningImage {
    /// As the container was made with.
    pub name: String,
    pub id: String,
    /// Of what the registry had: the whole and the part for this kind of machine.
    pub digests: Vec<String>,
    pub labels: BTreeMap<String, String>,
    /// Whether the image comes with a health check.
    pub has_check: bool,
}

/// So many lines of the log surely have a whole run in them.
const LINES: u32 = 1000;
/// This is only on the machine.
const READING: Duration = Duration::from_secs(60);
/// Podman asks one registry after the other.
const LOOKING: Duration = Duration::from_secs(5 * 60);
/// Some images have thousands of tags, which come in pages.
const LISTING: Duration = Duration::from_secs(2 * 60);

impl Machine {
    /// The timer that has podman update containers. `None` if podman came without it.
    pub async fn update_timer(&self) -> Result<Option<Timer>> {
        self.one_timer(TIMER).await
    }

    /// Turns it on or off, for good.
    pub async fn set_update_timer(&self, on: bool) -> Result<()> {
        // Some systems enable it for every user, which `disable` can't undo.
        let script = if on {
            "systemctl --user unmask -- \"$1\" 2>/dev/null\n\
             exec systemctl --user enable --now -- \"$1\""
        } else {
            "systemctl --user disable --now -- \"$1\" || exit\n\
             if systemctl --user is-enabled --quiet -- \"$1\"; then\n\
               exec systemctl --user mask --now -- \"$1\"\n\
             fi"
        };
        let what = if on {
            "systemctl enable"
        } else {
            "systemctl disable"
        };
        self.transport()?
            .run(Cmd::script(what, script).arg(TIMER))
            .await?;
        Ok(())
    }

    /// Has podman update everything now. Doesn't wait for it.
    pub async fn update_now(&self) -> Result<()> {
        self.systemd()?.start_only(SERVICE).await
    }
}

/// Whether one of them is going on now.
pub fn is_running(timer: &Timer) -> bool {
    let run = timer.run.as_ref();
    run.is_some_and(|run| run.active == Active::Activating)
}

impl Transport {
    /// What podman did the last time, from its log. `None` if there is nothing about it.
    pub async fn last_update_run(&self) -> Result<Option<LastRun>> {
        let Some(service) = ServiceName::parse(SERVICE) else {
            return Ok(None);
        };
        Ok(last_run(&self.logs(&service, LINES).await?))
    }

    /// What a run would do now. Podman asks the registries, and changes nothing.
    pub async fn waiting_updates(&self) -> Result<Updates> {
        let what = "podman auto-update --dry-run";
        let script = "exec podman auto-update --dry-run --format json";
        let out = self
            .output(Cmd::script(what, script).timeout(LOOKING))
            .await?;
        // If only some of them fail, it lists all the same.
        let (text, said) = (out.text(), out.stderr.trim());
        let problem = (out.code != 0).then(|| without_prefix(said));
        if text.trim().is_empty() {
            return match problem {
                Some(message) => Err(Error::Failed {
                    what: what.to_string(),
                    code: out.code,
                    message,
                }),
                None => Ok(Updates::default()),
            };
        }
        let rows: Vec<Row> = serde_json::from_str(&text).map_err(|e| Error::Unexpected {
            what: what.to_string(),
            detail: e.to_string(),
        })?;
        Ok(Updates {
            all: rows.into_iter().filter_map(Row::update).collect(),
            problem,
        })
    }

    /// The full names of these images, of which some may have short ones. Those that
    /// can't be told, because the image isn't on the machine, are left out.
    pub async fn full_names(&self, images: &[&str]) -> Result<BTreeMap<String, ImageRef>> {
        let parsed = images
            .iter()
            .filter_map(|image| Some((*image, ImageRef::parse(image)?)));
        let (full, short): (Vec<_>, Vec<_>) = parsed.partition(|(_, parsed)| parsed.is_full());
        let mut names: BTreeMap<_, _> = full
            .into_iter()
            .map(|(image, parsed)| (image.to_string(), parsed))
            .collect();
        if short.is_empty() {
            return Ok(names);
        }
        let script = r#"
for i; do
  names=$(podman image inspect --format '{{range .RepoTags}}{{.}} {{end}}' -- "$i" 2>/dev/null) &&
    printf '%s\t%s\n' "$i" "$names"
done
exit 0
"#;
        let cmd = Cmd::script("podman image inspect", script).timeout(Duration::from_secs(60));
        let cmd = short.iter().fold(cmd, |cmd, (image, _)| cmd.arg(*image));
        let text = self.run(cmd).await?.text();
        let known: BTreeMap<&str, &str> = text.lines().filter_map(|l| l.split_once('\t')).collect();
        names.extend(short.into_iter().filter_map(|(image, parsed)| {
            let full = parsed.full(known.get(image)?.split_whitespace())?;
            Some((image.to_string(), full))
        }));
        Ok(names)
    }

    /// All tags the registry has for an image. It needs its full name, without a tag.
    pub async fn tags(&self, repository: &str) -> Result<Vec<String>> {
        let what = "podman search --list-tags";
        let script = "exec podman search --list-tags --limit 1000000 --format json -- \"$1\"";
        let cmd = Cmd::script(what, script).arg(repository).timeout(LISTING);
        let found = self.run(cmd).await.map_err(tidy)?;
        let found: Vec<Listing> =
            serde_json::from_str(&found.text()).map_err(|e| Error::Unexpected {
                what: what.to_string(),
                detail: e.to_string(),
            })?;
        Ok(found.into_iter().flat_map(|listing| listing.tags).collect())
    }

    /// Whether two images in a registry are the same now. Nothing is downloaded.
    pub async fn are_same(&self, one: &ImageRef, other: &ImageRef) -> Result<bool> {
        let (one, other) = tokio::try_join!(self.manifest(one), self.manifest(other))?;
        Ok(one == other)
    }

    /// The images of all containers that are up, by the name of their service.
    pub async fn running_images(&self) -> Result<BTreeMap<String, RunningImage>> {
        let what = "podman ps";
        let cmd = Cmd::script(what, "exec podman ps --format json").timeout(READING);
        let containers: Vec<Container> = read(what, &self.run(cmd).await?.text())?;
        let ids: BTreeSet<&str> = containers.iter().map(|c| c.image_id.as_str()).collect();
        if ids.is_empty() {
            return Ok(BTreeMap::new());
        }
        let what = "podman image inspect";
        let cmd = Cmd::script(what, "podman image inspect -- \"$@\"; exit 0").timeout(READING);
        let cmd = ids.iter().fold(cmd, |cmd, id| cmd.arg(*id));
        let images: Vec<Inspected> = read(what, &self.run(cmd).await?.text())?;
        let images: BTreeMap<&str, &Inspected> = images
            .iter()
            .map(|image| (image.id.as_str(), image))
            .collect();
        let found = containers.iter().filter_map(|container| {
            let service = container.labels.as_ref()?.get("PODMAN_SYSTEMD_UNIT")?;
            let image = images.get(container.image_id.as_str())?;
            Some((service.clone(), image.running(&container.image)))
        });
        Ok(found.collect())
    }

    /// Whether this tag stands for the image now. Nothing is downloaded.
    pub async fn is_image(&self, tag: &ImageRef, image: &RunningImage) -> Result<bool> {
        Ok(is_in(&self.manifest(tag).await?, image))
    }

    async fn manifest(&self, image: &ImageRef) -> Result<String> {
        let what = "podman manifest inspect";
        let image = image.to_string();
        let cmd = Cmd::program(&["podman", "manifest", "inspect", "--", &image]);
        let out = self.output(cmd.timeout(Duration::from_secs(30))).await?;
        if out.code == 0 {
            return Ok(out.text());
        }
        // Older ones can't show an image for a single kind of machine, but the
        // complaint about it has all of it.
        if out.stderr.contains("schemaVersion") {
            return Ok(out.stderr);
        }
        Err(Error::Failed {
            what: what.to_string(),
            code: out.code,
            message: without_prefix(out.stderr.trim()),
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Row {
    unit: String,
    image: String,
    updated: String,
}

impl Row {
    fn update(self) -> Option<Update> {
        Some(Update {
            done: done(&self.updated)?,
            service: self.unit,
            image: self.image,
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Listing {
    tags: Vec<String>,
}

fn done(word: &str) -> Option<Done> {
    match word {
        "false" => Some(Done::Nothing),
        "pending" => Some(Done::Waiting),
        "true" => Some(Done::Updated),
        "rolled back" => Some(Done::RolledBack),
        "failed" => Some(Done::Failed),
        _ => None,
    }
}

fn without_prefix(message: &str) -> String {
    message.trim_start_matches("Error: ").to_string()
}

fn tidy(error: Error) -> Error {
    match error {
        Error::Failed {
            what,
            code,
            message,
        } => Error::Failed {
            what,
            code,
            message: without_prefix(&message),
        },
        error => error,
    }
}

/// A manifest names the images for each kind of machine, or if there is only one, what
/// podman takes as its id.
fn is_in(manifest: &str, image: &RunningImage) -> bool {
    let digests = image
        .digests
        .iter()
        .filter_map(|d| d.rsplit_once("sha256:"));
    let mut names = digests.map(|(_, hash)| hash).chain([image.id.as_str()]);
    names.any(|hash| hash.len() == 64 && manifest.contains(hash))
}

fn read<T: serde::de::DeserializeOwned>(what: &str, text: &str) -> Result<T> {
    let text = if text.trim().is_empty() { "[]" } else { text };
    serde_json::from_str(text).map_err(|e| Error::Unexpected {
        what: what.to_string(),
        detail: e.to_string(),
    })
}

/// From `podman ps`.
#[derive(Debug, Deserialize)]
struct Container {
    #[serde(rename = "Image", default)]
    image: String,
    #[serde(rename = "ImageID", default)]
    image_id: String,
    #[serde(rename = "Labels")]
    labels: Option<BTreeMap<String, String>>,
}

/// From `podman image inspect`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Inspected {
    id: String,
    repo_digests: Option<Vec<String>>,
    labels: Option<BTreeMap<String, String>>,
    healthcheck: Option<Healthcheck>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Healthcheck {
    test: Option<Vec<String>>,
}

impl Inspected {
    fn running(&self, name: &str) -> RunningImage {
        let test = self
            .healthcheck
            .as_ref()
            .and_then(|check| check.test.as_ref());
        RunningImage {
            name: name.to_string(),
            id: self.id.clone(),
            digests: self.repo_digests.clone().unwrap_or_default(),
            labels: self.labels.clone().unwrap_or_default(),
            has_check: test.is_some_and(|test| test.first().is_some_and(|how| how != "NONE")),
        }
    }
}

/// The last run in podman's log. Its table is at the end, after everything about the
/// downloads, and what went wrong is below it.
fn last_run(log: &[LogLine]) -> Option<LastRun> {
    let from_podman = |line: &&LogLine| line.program == "podman";
    let is_header = |line: &str| {
        let words: Vec<_> = line.split_whitespace().collect();
        words == ["UNIT", "CONTAINER", "IMAGE", "POLICY", "UPDATED"]
    };
    // One that is going on, or was stopped, has neither.
    let says = |line: &&LogLine| is_header(&line.message) || line.message.starts_with("Error: ");
    let run = &log.iter().rev().filter(from_podman).find(says)?.run;
    let lines: Vec<_> = log
        .iter()
        .filter(from_podman)
        .filter(|line| line.run == *run)
        .collect();
    // It's missing if podman gave up before.
    let table = lines.iter().rposition(|line| is_header(&line.message));
    let rest = table.map_or(&lines[..], |at| &lines[at + 1..]);
    let all = match table {
        Some(_) => rest.iter().map_while(|line| row(&line.message)).collect(),
        None => Vec::new(),
    };
    let problem: Vec<_> = rest
        .iter()
        .map(|line| line.message.trim_end())
        .skip_while(|line| !line.starts_with("Error: "))
        .collect();
    // The table comes last, so that's when it was done.
    let done = table.map_or_else(|| lines.last(), |at| lines.get(at))?;
    Some(LastRun {
        at: done.time,
        updates: Updates {
            all,
            problem: (!problem.is_empty()).then(|| without_prefix(problem.join("\n").trim())),
        },
    })
}

/// `web.service  1d787c72e473 (web)  docker.io/library/nginx:1  registry  false`
fn row(line: &str) -> Option<Update> {
    let columns: Vec<_> = line
        .split("  ")
        .map(str::trim)
        .filter(|column| !column.is_empty())
        .collect();
    let [service, _, image, _, updated] = columns[..] else {
        return None;
    };
    Some(Update {
        service: service.to_string(),
        image: image.to_string(),
        done: done(updated)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(lines: &[(Option<&str>, &str, &str)]) -> Vec<LogLine> {
        let lines = lines.iter().zip(1..);
        lines
            .map(|((run, program, message), time)| LogLine {
                time,
                run: run.map(str::to_string),
                program: program.to_string(),
                message: message.to_string(),
            })
            .collect()
    }

    // From podman 4.9, as in 5 and 6.
    const HEADER: &str = "            UNIT              CONTAINER                        IMAGE                  POLICY      UPDATED";
    const BACK: &str = "            web.service       1d787c72e473 (systemd-web)       localhost:5005/app:17  registry    rolled back";
    const FAILED: &str = "            gone.service      513accd864c6 (gone)              localhost:5005/app:no  registry    failed";

    #[test]
    fn the_last_run_from_the_log() {
        let (a, b) = (Some("a"), Some("b"));
        let log = log(&[
            (a, "podman", HEADER),
            (a, "podman", BACK),
            (b, "systemd", "Starting podman-auto-update.service…"),
            (b, "podman", "Trying to pull localhost:5005/app:17..."),
            (b, "podman", HEADER),
            (b, "podman", BACK),
            (b, "podman", FAILED),
            (b, "podman", "Error: 2 errors occurred:"),
            (b, "podman", "\t* manifest unknown"),
            (b, "systemd", "Failed to start podman-auto-update.service."),
        ]);
        let run = last_run(&log).unwrap();
        assert_eq!(run.at, 5);
        let update = |service: &str, image: &str, done| Update {
            service: service.to_string(),
            image: image.to_string(),
            done,
        };
        assert_eq!(
            run.updates.all,
            [
                update("web.service", "localhost:5005/app:17", Done::RolledBack),
                update("gone.service", "localhost:5005/app:no", Done::Failed),
            ]
        );
        assert_eq!(
            run.updates.problem.as_deref(),
            Some("2 errors occurred:\n\t* manifest unknown")
        );
    }

    #[test]
    fn what_a_tag_stands_for() {
        let [whole, part, id] = ["a", "b", "c"].map(|c| c.repeat(64));
        let image = RunningImage {
            id: id.clone(),
            digests: vec![
                format!("x.io/a@sha256:{whole}"),
                format!("x.io/a@sha256:{part}"),
            ],
            ..RunningImage::default()
        };
        let several = format!(r#"{{"manifests": [{{"digest": "sha256:{part}"}}]}}"#);
        assert!(is_in(&several, &image));
        let single = format!(r#"{{"config": {{"digest": "sha256:{id}"}}}}"#);
        assert!(is_in(&single, &image));
        assert!(!is_in(&several.replace('b', "d"), &image));
        assert!(!is_in("{}", &RunningImage::default()));
    }

    #[test]
    fn a_run_without_a_table() {
        let (a, b) = (Some("a"), Some("b"));
        let nothing = log(&[
            (a, "podman", HEADER),
            (a, "podman", BACK),
            (b, "podman", "Error: no space left on device"),
        ]);
        let run = last_run(&nothing).unwrap();
        assert_eq!(run.updates.all, []);
        assert_eq!(
            run.updates.problem.as_deref(),
            Some("no space left on device")
        );
        // What podman removed afterwards is no problem, and no update.
        let clean = log(&[(a, "podman", HEADER), (a, "podman", "f7f1c0704bcd")]);
        assert_eq!(last_run(&clean).unwrap().updates, Updates::default());
        assert_eq!(last_run(&log(&[(a, "systemd", "Starting…")])), None);
        // One that isn't over says nothing yet.
        let going_on = log(&[(a, "podman", HEADER), (b, "podman", "Trying to pull x...")]);
        assert_eq!(last_run(&going_on).unwrap().at, 1);
    }
}
