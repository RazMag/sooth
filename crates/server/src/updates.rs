//! New images: podman's own updates on each machine, and which tags there are.
//!
//! What registries say is kept in memory only. It's asked for when someone looks at
//! it, and again after [`KEEP`].

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use futures_util::StreamExt;
use host::model::{LiveUnit, Snapshot, with_drop_ins};
use host::updates::{self, is_running};
use host::{Error, Machine};
use quadlet::image::ImageRef;
use quadlet::version::{self, is_series, series};
use quadlet::{AutoUpdate, Unit, UnitKind};
use serde::Deserialize;

use crate::App;
use crate::api::Json;
use crate::beside::{bad, not_edited};
use crate::error::ApiError;
use crate::machines::One;
use crate::types::{
    ContainerTag, FileText, ImageUpdate, ImageUpdates, Series, SeriesCheck, SetUpdateTimer,
    UpdateRun, UpdateSuggestion, WantedUpdates, millis,
};
use crate::units::{Address, change, find};

/// Registries don't like to be asked often, and most have a limit.
const KEEP: Duration = Duration::from_secs(6 * 60 * 60);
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
}

/// What has to be asked for.
#[derive(Debug, Default, PartialEq, Eq)]
struct Missing {
    waiting: bool,
    images: BTreeSet<String>,
}

impl Found {
    fn known(&self) -> MutexGuard<'_, Known> {
        // Whatever is in there is whole: it's only ever put in at once.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Known {
    fn missing(&self, snapshot: &Snapshot, last: Option<u64>) -> Missing {
        let is_new = |since: Instant| since.elapsed() < KEEP;
        let waiting = self.waiting.as_ref();
        let images = versions(snapshot).map(|(_, name, _)| name.to_string());
        Missing {
            waiting: !waiting
                .is_some_and(|w| w.after == last && w.of == updating(snapshot) && is_new(w.since)),
            images: images
                .filter(|name| !self.tags.get(name).is_some_and(|t| is_new(t.since)))
                .collect(),
        }
    }
}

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
fn has_variables(name: &str) -> bool {
    name.contains(['$', '%'])
}

/// Asks in the background, unless that is going on already.
fn check(one: &One, missing: Missing, last: Option<u64>) {
    if !missing.waiting && missing.images.is_empty() {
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
        let (waiting, tags) = tokio::join!(
            async {
                if missing.waiting {
                    look(&machine, last, of).await
                } else {
                    None
                }
            },
            list(&machine, &missing.images),
        );
        let mut known = updates.known();
        known.checking = false;
        known.tags.extend(tags);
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
        Some((name.clone(), Tags { since, image, all }))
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
    let (timer, last) = tokio::join!(one.machine.update_timer(), transport.last_update_run());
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
        let missing = one.updates.known().missing(&snapshot, at);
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
    }))
}

fn tags(known: &Known, snapshot: &Snapshot) -> Vec<ContainerTag> {
    let known = versions(snapshot).filter_map(|(live, name, image)| {
        let found = known.tags.get(name)?;
        let tag = image.tag.as_deref()?;
        let none: &[String] = &[];
        let (all, problem) = match &found.all {
            Ok(all) => (&***all, None),
            Err(why) => (none, Some(why.clone())),
        };
        let follow = series(tag, all).into_iter();
        Some(ContainerTag {
            file: live.unit.name.to_string(),
            moves: is_series(tag, all),
            follow: follow
                .map(|version::Series { tag, newest }| Series { tag, newest })
                .collect(),
            problem,
        })
    });
    known.collect()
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
    let everything = Known::default().missing(&snapshot, last);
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

/// `GET …/units/{file}/series?tag=16`: whether that tag is kept up to date. Some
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
        let all = series(image.tag.as_deref()?, &found.all.ok()?);
        let newest = all.into_iter().find(|s| s.tag == tag)?.newest;
        Some((image.with_tag(&tag), image.with_tag(&newest), newest))
    });
    let (follow, exact, newest) =
        checked.ok_or_else(|| bad(format!("{} can't follow {tag}", live.unit.name)))?;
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
    let name = live.image.as_ref().map(|image| image.name.as_str());
    let full = match name {
        // Not needed for that, and the machine may not know it.
        Some(name) if wanted.tag.is_some() || wanted.auto == Some(true) => {
            let mut names = machine.transport()?.full_names(&[name]).await?;
            names.remove(name)
        }
        _ => None,
    };
    let headers = [(header::CACHE_CONTROL, "no-store")];
    let suggested = suggestion(&machine.snapshot(), &live, &wanted, full)?;
    Ok((headers, axum::Json(suggested)))
}

fn suggestion(
    snapshot: &Snapshot,
    live: &LiveUnit,
    wanted: &WantedUpdates,
    full: Option<ImageRef>,
) -> Result<UpdateSuggestion, ApiError> {
    let file = &live.unit.name;
    let WantedUpdates { tag, auto } = wanted;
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
    // Drop-ins win over the file.
    let whole = with_drop_ins(&unit, &target.drop_ins, &snapshot.folder.drop_ins);
    let image_is_right = expected.is_none_or(|new| whole.get("Image") == Some(&*new));
    let auto_is_right = auto.is_none_or(|on| whole.file.auto_update().is_some() == on);
    if !(image_is_right && auto_is_right) {
        let key = if image_is_right {
            "AutoUpdate"
        } else {
            "Image"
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
        let all = known.missing(&snapshot, None);
        assert!(all.waiting);
        assert_eq!(Vec::from_iter(all.images), ["quay.io/a:1.2"]);
        let since = Instant::now();
        known.tags.insert(
            "quay.io/a:1.2".to_string(),
            Tags {
                since,
                image: ImageRef::parse("quay.io/a:1.2"),
                all: Ok(Arc::new(vec!["1".to_string(), "1.3".to_string()])),
            },
        );
        known.waiting = Some(Waiting {
            at: 0,
            since,
            after: Some(5),
            of: updating(&snapshot),
            updates: updates::Updates::default(),
        });
        assert_eq!(known.missing(&snapshot, Some(5)), Missing::default());
        // Podman has been at it since.
        assert!(known.missing(&snapshot, Some(6)).waiting);

        let tags = tags(&known, &snapshot);
        assert_eq!(tags.len(), 1);
        assert!(!tags[0].moves);
        assert_eq!(
            (&*tags[0].follow[0].tag, &*tags[0].follow[0].newest),
            ("1", "1.3")
        );
    }
}
