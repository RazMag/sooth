//! New images: podman's own updates on each machine, and which tags there are.
//!
//! What registries say is kept in memory only. It's asked for when someone looks at
//! it, and again after the time that is in the settings.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use futures_util::StreamExt;
use host::model::{LiveUnit, Snapshot, with_drop_ins};
use host::updates::{self, RunningImage, is_running};
use host::{Error, Machine, Transport};
use quadlet::image::ImageRef;
use quadlet::version::{self, covered, is_series, series, upgrades};
use quadlet::{AutoUpdate, Unit, UnitKind};
use serde::Deserialize;

use crate::App;
use crate::api::Json;
use crate::beside::{bad, not_edited};
use crate::error::ApiError;
use crate::images::{self, health};
use crate::machines::One;
use crate::types::{
    ContainerImage, ContainerTag, FileText, HealthCheck, ImageUpdate, ImageUpdates, SeriesCheck,
    SetUpdateTimer, UpdateRun, UpdateSuggestion, WantedUpdates, millis,
};
use crate::units::{Address, change, find};

/// Registries don't like to be asked often, and most have a limit. So that is the least
/// that can be set.
pub(crate) const LEAST: u64 = 60 * 60;
/// So many registries are asked at once.
const AT_ONCE: usize = 4;

/// What was found out about a machine's images.
#[derive(Debug, Default)]
pub(crate) struct Found(Mutex<Known>);

#[derive(Debug, Default)]
struct Known {
    checking: bool,
    waiting: Option<Waiting>,
    /// By what the quadlets call the image.
    tags: BTreeMap<String, Tags>,
    /// Which version an image is, by its id and the tag it was compared with. `None` if
    /// that can't be told.
    versions: BTreeMap<(String, String), Option<String>>,
}

#[derive(Debug)]
struct Waiting {
    /// By the machine sooth runs on, in milliseconds since 1970.
    at: u64,
    since: Instant,
    /// The last run there was then. After another one this isn't true any more.
    after: Option<u64>,
    /// The containers there were to update then.
    of: BTreeSet<(String, String)>,
    updates: updates::Updates,
}

#[derive(Debug, Clone)]
struct Tags {
    since: Instant,
    /// With its full name.
    image: Option<ImageRef>,
    all: Result<Arc<Vec<String>>, String>,
    /// Worked out only once, because there can be thousands.
    choice: Choice,
}

/// What else a container could have in place of its tag.
#[derive(Debug, Clone, Default)]
struct Choice {
    moves: bool,
    follow: Vec<version::Series>,
    upgrades: Vec<version::Upgrade>,
}

impl Choice {
    fn new(tag: &str, all: &[String]) -> Self {
        Self {
            moves: is_series(tag, all),
            follow: series(tag, all),
            upgrades: upgrades(tag, all),
        }
    }
}

/// What has to be asked for.
#[derive(Debug, Default, PartialEq, Eq)]
struct Missing {
    waiting: bool,
    images: BTreeSet<String>,
    versions: Vec<Unknown>,
}

/// An image that doesn't say which version it is.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Unknown {
    image: RunningImage,
    /// What it's a version of.
    series: ImageRef,
    /// The newest versions there are.
    candidates: Vec<String>,
}

/// So many of them are compared with an image that doesn't say its own.
const CANDIDATES: usize = 3;

impl Found {
    fn known(&self) -> MutexGuard<'_, Known> {
        // Whatever is in there is whole: it's only ever put in at once.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Known {
    /// `keep` is for how long an answer counts.
    fn missing(&self, snapshot: &Snapshot, last: Option<u64>, keep: Duration) -> Missing {
        let is_new = |since: Instant| since.elapsed() < keep;
        let waiting = self.waiting.as_ref();
        let images = versions(snapshot).map(|(_, name, _)| name.to_string());
        Missing {
            waiting: !waiting
                .is_some_and(|w| w.after == last && w.of == updating(snapshot) && is_new(w.since)),
            images: images
                .filter(|name| !self.tags.get(name).is_some_and(|t| is_new(t.since)))
                .collect(),
            versions: Vec::new(),
        }
    }

    /// The running images without a version of their own, of which it can be found out.
    fn unknown(&self, snapshot: &Snapshot, running: &Running) -> Vec<Unknown> {
        let unknown = versions(snapshot).filter_map(|(live, name, _)| {
            let image = running.get(live.service.as_str())?;
            let found = self.tags.get(name)?;
            // It can still have an earlier one.
            let has = ImageRef::parse(&image.name)?;
            let full = found.image.as_ref()?;
            let tag = has.tag.clone().filter(|_| has == *full)?;
            let key = (image.id.clone(), tag.clone());
            if !found.choice.moves
                || images::version(image).is_some()
                || self.versions.contains_key(&key)
            {
                return None;
            }
            let mut candidates = covered(&tag, found.all.as_ref().ok()?);
            candidates.truncate(CANDIDATES);
            Some(Unknown {
                image: image.clone(),
                series: has,
                candidates,
            })
        });
        let mut unknown: Vec<_> = unknown.collect();
        unknown.dedup();
        unknown
    }

    /// The version a container has now, if it's sure.
    fn version(&self, image: &RunningImage) -> Option<String> {
        if let Some(version) = images::version(image) {
            return Some(version.to_string());
        }
        let has = ImageRef::parse(&image.name)?;
        let tag = has.tag.clone()?;
        if let Some(found) = self.versions.get(&(image.id.clone(), tag.clone())) {
            return found.clone();
        }
        let mut known = self.tags.values();
        let about = known.find(|tags| tags.image.as_ref() == Some(&has))?;
        let is_exact = about.all.is_ok() && !about.choice.moves && has.version().is_some();
        is_exact.then_some(tag)
    }
}

/// By the name of the service.
type Running = BTreeMap<String, RunningImage>;

/// The containers with a version in their tag, and what they call their image.
fn versions(snapshot: &Snapshot) -> impl Iterator<Item = (&LiveUnit, &str, ImageRef)> {
    snapshot.units.values().filter_map(|live| {
        let name = &live.image.as_ref()?.name;
        let image = ImageRef::parse(name)?;
        let asked = image.version().is_some() && !image.is_local() && !has_variables(name);
        asked.then_some((&**live, name.as_str(), image))
    })
}

/// The containers podman may update, with their images.
fn updating(snapshot: &Snapshot) -> BTreeSet<(String, String)> {
    let units = snapshot.units.values();
    let mine = units.filter(|live| live.whole.file.auto_update().is_some());
    mine.filter_map(|live| {
        Some((
            live.unit.name.to_string(),
            live.image.as_ref()?.name.clone(),
        ))
    })
    .collect()
}

/// Only podman or systemd can fill them in.
pub(crate) fn has_variables(name: &str) -> bool {
    name.contains(['$', '%'])
}

/// Asks in the background, unless that is going on already.
fn check(one: &One, missing: Missing, last: Option<u64>) {
    if !missing.waiting && missing.images.is_empty() && missing.versions.is_empty() {
        return;
    }
    {
        let mut known = one.updates.known();
        if known.checking {
            return;
        }
        known.checking = true;
    }
    let One {
        machine, updates, ..
    } = one.clone();
    let of = updating(&machine.snapshot());
    tokio::spawn(async move {
        let (waiting, tags, versions) = tokio::join!(
            async {
                if missing.waiting {
                    look(&machine, last, of).await
                } else {
                    None
                }
            },
            list(&machine, &missing.images),
            tell(&machine, missing.versions),
        );
        let mut known = updates.known();
        known.checking = false;
        known.tags.extend(tags);
        known.versions.extend(versions);
        if waiting.is_some() {
            known.waiting = waiting;
        }
    });
}

/// `None` if there was no connection, which says nothing about the images.
fn answered<T>(result: host::Result<T>) -> Option<Result<T, String>> {
    match result {
        Ok(found) => Some(Ok(found)),
        Err(Error::Ssh(_) | Error::Offline) => None,
        Err(why) => Some(Err(why.to_string())),
    }
}

async fn look(
    machine: &Machine,
    last: Option<u64>,
    of: BTreeSet<(String, String)>,
) -> Option<Waiting> {
    let transport = machine.transport().ok()?;
    let updates = answered(transport.waiting_updates().await)?;
    Some(Waiting {
        at: millis(std::time::SystemTime::now()),
        since: Instant::now(),
        after: last,
        of,
        updates: updates.unwrap_or_else(|why| updates::Updates {
            all: Vec::new(),
            problem: Some(why),
        }),
    })
}

/// Finds out which version these images are, by asking the registry which one is the same.
async fn tell(
    machine: &Machine,
    unknown: Vec<Unknown>,
) -> BTreeMap<(String, String), Option<String>> {
    let Ok(transport) = machine.transport() else {
        return BTreeMap::new();
    };
    let asked = unknown.into_iter().map(async |one| {
        let mut version = None;
        for tag in &one.candidates {
            let exact = one.series.with_tag(tag);
            // If it can't be asked, it isn't known. That is all there is to it.
            if answered(transport.is_image(&exact, &one.image).await)?.unwrap_or(false) {
                version = Some(tag.clone());
                break;
            }
        }
        Some(((one.image.id.clone(), one.series.tag.clone()?), version))
    });
    let asked = futures_util::stream::iter(asked).buffer_unordered(AT_ONCE);
    asked.filter_map(std::future::ready).collect().await
}

async fn list(machine: &Machine, images: &BTreeSet<String>) -> BTreeMap<String, Tags> {
    let Ok(transport) = machine.transport() else {
        return BTreeMap::new();
    };
    let names: Vec<&str> = images.iter().map(String::as_str).collect();
    let Some(full) = answered(transport.full_names(&names).await) else {
        return BTreeMap::new();
    };
    let full = full.unwrap_or_default();
    // Several containers can have the same image with other tags.
    let repositories: BTreeSet<String> = full.values().map(|i| i.repository.clone()).collect();
    let asked = repositories.into_iter().map(async |repository: String| {
        let tags = answered(transport.tags(&repository).await)?;
        Some((repository, tags.map(Arc::new)))
    });
    let asked = futures_util::stream::iter(asked).buffer_unordered(AT_ONCE);
    let tags: BTreeMap<_, _> = asked.filter_map(std::future::ready).collect().await;
    let since = Instant::now();
    let found = images.iter().filter_map(|name| {
        let image = full.get(name).cloned();
        let all = match &image {
            Some(image) => tags.get(&image.repository)?.clone(),
            None => Err(short_name(name)),
        };
        let tag = image.as_ref().and_then(|image| image.tag.as_deref());
        let choice = match (tag, &all) {
            (Some(tag), Ok(all)) => Choice::new(tag, all),
            _ => Choice::default(),
        };
        let tags = Tags {
            since,
            image,
            all,
            choice,
        };
        Some((name.clone(), tags))
    });
    found.collect()
}

fn short_name(name: &str) -> String {
    format!(
        "{name} is a short name, and podman knows its registry only once the image is on the machine"
    )
}

/// `GET /api/machines/{machine}/updates`: never waits for a registry. If something is
/// missing it says `checking`, and has to be asked again.
pub(crate) async fn read(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<axum::Json<ImageUpdates>, ApiError> {
    let one = app.machines.one(&id)?;
    let transport = one.machine.transport()?;
    let (timer, last, images) = tokio::join!(
        one.machine.update_timer(),
        transport.last_update_run(),
        transport.running_images()
    );
    // If podman can't say, `problem` tells why: it's asked what is waiting, too.
    let images = images.unwrap_or_default();
    let timer = timer?;
    let running = timer.as_ref().is_some_and(is_running);
    // The rest of the page doesn't need the log.
    let (last, log_problem) = match last {
        Ok(last) => (last, None),
        Err(why) => (None, Some(why.to_string())),
    };
    let snapshot = one.machine.snapshot();
    let at = last.as_ref().map(|last| last.at);
    // Not while podman changes what would be found.
    if !running {
        let mut missing = one
            .updates
            .known()
            .missing(&snapshot, at, app.settings.keep());
        missing.versions = one.updates.known().unknown(&snapshot, &images);
        check(&one, missing, at);
    }
    let known = one.updates.known();
    let waiting = known.waiting.as_ref();
    let updates = |found: &updates::Updates| -> Vec<ImageUpdate> {
        let all = found.all.iter();
        all.map(|update| ImageUpdate::new(update, &snapshot))
            .collect()
    };
    Ok(axum::Json(ImageUpdates {
        timer: timer.map(Into::into),
        running,
        last: last.map(|last| UpdateRun {
            at: last.at / 1000,
            updates: updates(&last.updates),
            problem: last.updates.problem,
        }),
        log_problem,
        checking: known.checking,
        checked: waiting.map(|w| w.at),
        waiting: waiting.map(|w| updates(&w.updates)).unwrap_or_default(),
        problem: waiting.and_then(|w| w.updates.problem.clone()),
        tags: tags(&known, &snapshot),
        images: containers(&known, &snapshot, &images),
    }))
}

fn tags(known: &Known, snapshot: &Snapshot) -> Vec<ContainerTag> {
    let known = versions(snapshot).filter_map(|(live, name, image)| {
        let found = known.tags.get(name)?;
        // With the name of the registry, so that it's the same on all machines.
        let image = found.image.as_ref().unwrap_or(&image);
        let choice = found.choice.clone();
        Some(ContainerTag {
            file: live.unit.name.to_string(),
            image: image.repository.clone(),
            moves: choice.moves,
            follow: choice.follow.into_iter().map(Into::into).collect(),
            upgrades: choice.upgrades.into_iter().map(Into::into).collect(),
            problem: found.all.as_ref().err().cloned(),
        })
    });
    known.collect()
}

fn containers(known: &Known, snapshot: &Snapshot, running: &Running) -> Vec<ContainerImage> {
    let containers = snapshot.units.values().filter_map(|live| {
        let name = &live.image.as_ref()?.name;
        let image = running.get(live.service.as_str());
        let full = known.tags.get(name).and_then(|tags| tags.image.clone());
        let full = full.or_else(|| ImageRef::parse(name));
        Some(ContainerImage {
            file: live.unit.name.to_string(),
            version: image.and_then(|image| known.version(image)),
            page: full.and_then(|full| images::page(&full, image)),
            health: images::health(&live.whole, image),
        })
    });
    containers.collect()
}

/// `POST /api/machines/{machine}/updates/check`: asks everyone again, in the background.
pub(crate) async fn check_again(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let one = app.machines.one(&id)?;
    let last = one.machine.transport()?.last_update_run().await;
    let last = last.ok().flatten().map(|last| last.at);
    let snapshot = one.machine.snapshot();
    let everything = Known::default().missing(&snapshot, last, Duration::MAX);
    check(&one, everything, last);
    Ok(StatusCode::ACCEPTED)
}

/// `PUT /api/machines/{machine}/updates/timer`: whether podman looks for new images by
/// itself.
pub(crate) async fn set_timer(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Json(SetUpdateTimer { on }): Json<SetUpdateTimer>,
) -> Result<StatusCode, ApiError> {
    let machine = app.machines.find(&id)?;
    let work = async move { Ok(machine.set_update_timer(on).await?) };
    let what = if on {
        "turn on updates"
    } else {
        "turn off updates"
    };
    change(&app, id.clone(), what, id, work).await
}

/// `POST /api/machines/{machine}/updates/run`: has podman update everything that has
/// `AutoUpdate=`. Answers as soon as that has begun.
pub(crate) async fn run(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let machine = app.machines.find(&id)?;
    let work = async move { Ok(machine.update_now().await?) };
    change(&app, id.clone(), "update now", id, work).await
}

#[derive(Debug, Deserialize)]
pub(crate) struct Tag {
    tag: String,
}

/// `GET …/units/{file}/series?tag=17`: whether that tag is kept up to date. Some
/// projects have a `16` that they never touch again.
pub(crate) async fn check_series(
    State(app): State<Arc<App>>,
    address: Address,
    Query(Tag { tag }): Query<Tag>,
) -> Result<axum::Json<SeriesCheck>, ApiError> {
    let (machine, live) = find(&app, &address)?;
    let one = app.machines.one(&address.0.0)?;
    let found = live
        .image
        .as_ref()
        .and_then(|image| one.updates.known().tags.get(&image.name).cloned());
    let checked = found.and_then(|found| {
        let image = found.image?;
        let all = found.all.ok()?;
        let newest = covered(&tag, &all).into_iter().next();
        let newest = newest.filter(|_| all.contains(&tag))?;
        Some((image.with_tag(&tag), image.with_tag(&newest), newest))
    });
    let (follow, exact, newest) = checked.ok_or_else(|| {
        bad(format!(
            "{tag} isn't a series of {}'s image",
            live.unit.name
        ))
    })?;
    let same = machine.transport()?.are_same(&follow, &exact).await?;
    Ok(axum::Json(SeriesCheck { newest, same }))
}

/// `POST …/units/{file}/updates`: the quadlet with another tag, or with updates turned
/// on or off. It's for the editor: nothing is written before someone has seen it.
pub(crate) async fn suggest(
    State(app): State<Arc<App>>,
    address: Address,
    Json(wanted): Json<WantedUpdates>,
) -> Result<impl IntoResponse, ApiError> {
    let (machine, live) = find(&app, &address)?;
    let full = if wanted.tag.is_some() || wanted.auto == Some(true) {
        full_name(machine.transport()?, &live).await?
    } else {
        // Not needed for that, and the machine may not know it.
        None
    };
    let headers = [(header::CACHE_CONTROL, "no-store")];
    let suggested = suggestion(&machine.snapshot(), &live, &wanted, full)?;
    Ok((headers, axum::Json(suggested)))
}

/// The image a container is to have, with its registry. `None` if only podman could tell,
/// and doesn't have it.
pub(crate) async fn full_name(
    transport: &Transport,
    live: &LiveUnit,
) -> Result<Option<ImageRef>, ApiError> {
    let Some(image) = &live.image else {
        return Ok(None);
    };
    let mut names = transport.full_names(&[&image.name]).await?;
    Ok(names.remove(&image.name))
}

pub(crate) fn suggestion(
    snapshot: &Snapshot,
    live: &LiveUnit,
    wanted: &WantedUpdates,
    full: Option<ImageRef>,
) -> Result<UpdateSuggestion, ApiError> {
    let file = &live.unit.name;
    let WantedUpdates { tag, auto, wait } = wanted;
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    if let Some(tag) = tag.as_ref().filter(|tag| !tag.chars().all(allowed)) {
        return Err(bad(format!("{tag:?} can't be a tag")));
    }
    if file.kind() != UnitKind::Container {
        return Err(bad("only containers get new images".to_string()));
    }
    let image = live.image.as_ref();
    let image = image.ok_or_else(|| bad(format!("{file} has no image")))?;
    let from = image
        .from
        .as_ref()
        .and_then(|from| snapshot.units.get(from));
    let elsewhere = from.filter(|from| from.unit.name != *file);
    let new = match (tag, &full) {
        (Some(tag), Some(full)) => Some(full.with_tag(tag)),
        (None, full) => full.clone(),
        (Some(_), None) => return Err(bad(short_name(&image.name))),
    };
    // Changing the tag of an `.image` is a change to that file.
    let target = match (tag, elsewhere) {
        (Some(_), Some(from)) if auto.is_none() => from,
        (Some(_), Some(from)) => {
            let from = &from.unit.name;
            return Err(bad(format!(
                "its tag is in {from}, so change that by itself"
            )));
        }
        _ => live,
    };
    let mut unit = Unit::clone(&target.unit);
    let section = unit.kind().section();
    if *auto == Some(true) {
        let new = new.as_ref().ok_or_else(|| bad(short_name(&image.name)))?;
        if image.from.is_none() || new.is_local() {
            return Err(bad(format!("{} comes from no registry", image.name)));
        }
        if new.digest.is_some() {
            return Err(bad(format!("{} is only ever this one image", image.name)));
        }
        if let (Some(from), false) = (
            elsewhere,
            ImageRef::parse(&image.name).is_some_and(|i| i.is_full()),
        ) {
            // Podman wouldn't even start it.
            let from = &from.unit.name;
            return Err(bad(format!("write the full name in {from} first: {new}")));
        }
    }
    let mut expected = None;
    if let Some(new) = new
        .map(|new| new.to_string())
        .filter(|new| *new != image.name)
    {
        unit.file.set(section, "Image", &new).map_err(not_edited)?;
        expected = Some(new);
    }
    if let Some(on) = *auto {
        let policy = on.then_some(AutoUpdate::Registry);
        if live.whole.file.auto_update().is_some() != on {
            unit.file.set_auto_update(policy).map_err(not_edited)?;
        }
    }
    if *wait && health(&live.whole, None) != Some(HealthCheck::Waits) {
        let done = unit.file.set("Container", "Notify", "healthy");
        done.map_err(not_edited)?;
    }
    // Drop-ins win over the file.
    let whole = with_drop_ins(&unit, &target.drop_ins, &snapshot.folder.drop_ins);
    let image_is_right = expected.is_none_or(|new| whole.get("Image") == Some(&*new));
    let auto_is_right = auto.is_none_or(|on| whole.file.auto_update().is_some() == on);
    let wait_is_right = !wait || health(&whole, None) != Some(HealthCheck::Ignored);
    if !(image_is_right && auto_is_right && wait_is_right) {
        let key = match (image_is_right, auto_is_right) {
            (false, _) => "Image",
            (_, false) => "AutoUpdate",
            _ => "Notify",
        };
        return Err(bad(format!(
            "a drop-in of {} has {key}=, so change it there",
            unit.name
        )));
    }
    let suggested = unit.file.to_string();
    let FileText { text, hash, .. } = FileText::from(&target.unit.file);
    if suggested == text {
        return Err(bad(format!("{} says so already", unit.name)));
    }
    Ok(UpdateSuggestion {
        file: unit.name.to_string(),
        text,
        hash,
        suggested,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: Duration = Duration::from_secs(LEAST);
    use crate::testing::snapshot;

    fn suggested(
        files: &[(&str, &str, &str)],
        tag: Option<&str>,
        auto: Option<bool>,
        full: Option<&str>,
    ) -> Result<(String, String), String> {
        let snapshot = snapshot(files);
        let live = &snapshot.units[&quadlet::FileName::parse("web.container").unwrap()];
        let wanted = WantedUpdates {
            tag: tag.map(str::to_string),
            auto,
            wait: false,
        };
        let full = full.and_then(ImageRef::parse);
        suggestion(&snapshot, live, &wanted, full)
            .map(|s| (s.file, s.suggested))
            .map_err(|e| e.message().to_string())
    }

    const FULL: Option<&str> = Some("docker.io/library/nginx:1.25");

    #[test]
    fn a_series_and_updates_in_one_go() {
        // Podman doesn't start a container with a short name and `AutoUpdate=`.
        let files = [("", "web.container", "[Container]\nImage=nginx:1.25\n")];
        let (_, text) = suggested(&files, Some("1"), Some(true), FULL).unwrap();
        assert_eq!(
            text,
            "[Container]\nImage=docker.io/library/nginx:1\nAutoUpdate=registry\n"
        );
        let (_, text) = suggested(&files, None, Some(true), FULL).unwrap();
        assert!(
            text.contains("Image=docker.io/library/nginx:1.25\n"),
            "{text}"
        );
        assert!(
            suggested(&files, None, Some(true), None)
                .unwrap_err()
                .contains("short name")
        );
        assert!(
            suggested(&files, None, Some(false), None)
                .unwrap_err()
                .contains("already")
        );
    }

    #[test]
    fn turning_updates_off_leaves_the_image() {
        let text = "[Container]\nImage=nginx:1\nAutoUpdate=registry\n";
        let files = [("", "web.container", text)];
        let (_, text) = suggested(&files, None, Some(false), None).unwrap();
        assert_eq!(text, "[Container]\nImage=nginx:1\n");
    }

    #[test]
    fn a_tag_in_another_quadlet() {
        let files = [
            ("", "web.container", "[Container]\nImage=nginx.image\n"),
            ("", "nginx.image", "[Image]\nImage=nginx:1.25\n"),
        ];
        let (file, text) = suggested(&files, Some("1"), None, FULL).unwrap();
        assert_eq!(file, "nginx.image");
        assert_eq!(text, "[Image]\nImage=docker.io/library/nginx:1\n");
        let why = suggested(&files, None, Some(true), FULL).unwrap_err();
        assert!(why.contains("in nginx.image first"), "{why}");
        assert!(suggested(&files, Some("1"), Some(true), FULL).is_err());
    }

    #[test]
    fn what_cannot_be_updated() {
        let one = |image: &str| {
            let text = format!("[Container]\nImage={image}\n");
            suggested(
                &[("", "web.container", &text)],
                None,
                Some(true),
                Some(image),
            )
            .unwrap_err()
        };
        assert!(one("localhost/app:1").contains("no registry"));
        assert!(one("quay.io/app@sha256:abc").contains("only ever"));

        let sync =
            "[Container]\nImage=x\nEnvironment=SYNC_REMOTE=x\nEnvironment=SYNC_FOLDER=apps\n";
        let files = [
            (
                "apps/a",
                "web.container",
                "[Container]\nImage=quay.io/app:1\n",
            ),
            ("sooth", "apps-sync.container", sync),
        ];
        // It becomes a commit there.
        let done = suggested(&files, None, Some(true), Some("quay.io/app:1"));
        assert!(done.unwrap().1.contains("AutoUpdate=registry"));
    }

    #[test]
    fn a_drop_in_that_decides() {
        let on = "[Container]\nAutoUpdate=registry\n";
        let files = [
            ("", "web.container", "[Container]\nImage=quay.io/app:1\n"),
            ("container.d", "a.conf", on),
        ];
        let why = suggested(&files, None, Some(false), None).unwrap_err();
        assert!(why.contains("drop-in"), "{why}");
    }

    #[test]
    fn waiting_for_the_health_check() {
        let suggested = |text: &str, drop_in: &str| {
            let snapshot = snapshot(&[
                ("", "web.container", text),
                ("container.d", "a.conf", drop_in),
            ]);
            let live = &snapshot.units[&quadlet::FileName::parse("web.container").unwrap()];
            let wanted = WantedUpdates {
                tag: None,
                auto: None,
                wait: true,
            };
            suggestion(&snapshot, live, &wanted, None)
                .map(|s| s.suggested)
                .map_err(|e| e.message().to_string())
        };
        let text = "[Container]\nImage=quay.io/app:1\n";
        assert_eq!(
            suggested(text, "").unwrap(),
            format!("{text}Notify=healthy\n")
        );
        let why = suggested(text, "[Container]\nHealthCmd=x\nNotify=no\n").unwrap_err();
        assert!(why.contains("drop-in"), "{why}");
        let already = format!("{text}Notify=healthy\nHealthCmd=x\n");
        assert!(suggested(&already, "").unwrap_err().contains("already"));
    }

    #[test]
    fn which_version_is_running() {
        let snapshot = snapshot(&[
            ("", "a.container", "[Container]\nImage=quay.io/a:1\n"),
            ("", "b.container", "[Container]\nImage=quay.io/b:1.2\n"),
            // It has been changed, but not restarted.
            ("", "c.container", "[Container]\nImage=quay.io/a:2\n"),
        ]);
        let since = Instant::now();
        let all: Vec<String> = ["1", "1.2", "1.3", "2", "2.0"].map(str::to_string).into();
        let mut known = Known::default();
        for name in ["quay.io/a:1", "quay.io/b:1.2", "quay.io/a:2"] {
            let image = ImageRef::parse(name).unwrap();
            let tags = Tags {
                since,
                choice: Choice::new(image.tag.as_deref().unwrap(), &all),
                image: Some(image),
                all: Ok(Arc::new(all.clone())),
            };
            known.tags.insert(name.to_string(), tags);
        }
        let image = |name: &str| RunningImage {
            name: name.to_string(),
            id: "12".to_string(),
            ..RunningImage::default()
        };
        let running = Running::from([
            ("a.service".to_string(), image("quay.io/a:1")),
            ("b.service".to_string(), image("quay.io/b:1.2")),
            ("c.service".to_string(), image("quay.io/a:1")),
        ]);
        let unknown = known.unknown(&snapshot, &running);
        assert_eq!(unknown.len(), 1);
        assert_eq!(unknown[0].candidates, ["1.3", "1.2"]);
        assert_eq!(known.version(&image("quay.io/a:1")), None);
        // Its tag says it.
        assert_eq!(known.version(&image("quay.io/b:1.2")).unwrap(), "1.2");

        let key = ("12".to_string(), "1".to_string());
        known.versions.insert(key, Some("1.2".to_string()));
        assert!(known.unknown(&snapshot, &running).is_empty());
        assert_eq!(known.version(&image("quay.io/a:1")).unwrap(), "1.2");
    }

    #[test]
    fn asks_only_for_what_is_missing() {
        let snapshot = snapshot(&[
            ("", "a.container", "[Container]\nImage=quay.io/a:1.2\n"),
            ("", "b.container", "[Container]\nImage=quay.io/b:latest\n"),
            ("", "c.container", "[Container]\nImage=localhost/c:1\n"),
            ("", "d.container", "[Container]\nImage=quay.io/d:1.${X}\n"),
            (
                "",
                "e.container",
                "[Container]\nImage=quay.io/e:1@sha256:0\n",
            ),
        ]);
        let mut known = Known::default();
        let all = known.missing(&snapshot, None, HOUR);
        assert!(all.waiting);
        assert_eq!(Vec::from_iter(all.images), ["quay.io/a:1.2"]);
        let since = Instant::now();
        let all: Vec<String> = ["1", "1.3", "2.0"].map(str::to_string).into();
        known.tags.insert(
            "quay.io/a:1.2".to_string(),
            Tags {
                since,
                image: ImageRef::parse("quay.io/a:1.2"),
                choice: Choice::new("1.2", &all),
                all: Ok(Arc::new(all)),
            },
        );
        known.waiting = Some(Waiting {
            at: 0,
            since,
            after: Some(5),
            of: updating(&snapshot),
            updates: updates::Updates::default(),
        });
        assert_eq!(known.missing(&snapshot, Some(5), HOUR), Missing::default());
        // Podman has been at it since.
        assert!(known.missing(&snapshot, Some(6), HOUR).waiting);

        let tags = tags(&known, &snapshot);
        assert_eq!(tags.len(), 1);
        assert!(!tags[0].moves);
        assert_eq!(
            (&*tags[0].follow[0].tag, &*tags[0].follow[0].newest),
            ("1", "1.3")
        );
        assert_eq!(tags[0].image, "quay.io/a");
        assert_eq!(&*tags[0].upgrades[0].tag, "2.0");
    }
}
