//! One unit: `/api/machines/{machine}/units/{file}` and what is below it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use axum::Extension;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use futures_util::{Stream, StreamExt, stream};
use host::files::{FilePath, Revision, WriteError};
use host::journal::{self, Logs};
use host::model::{LiveUnit, Snapshot};
use host::systemd::Outcome;
use host::{ChangeError, Machine, Result};
use quadlet::ports::{Port, declare};
use quadlet::refs::references;
use quadlet::{FileName, FolderPath, InvalidName, QuadletFile, Unit, UnitKind};
use tokio::sync::mpsc;

use crate::App;
use crate::api::Json;
use crate::auth::Session;
use crate::beside::{bad, drop_ins, not_edited, own, own_at};
use crate::commits::{commit, source};
use crate::error::ApiError;
use crate::events::respond;
use crate::repos::Change;
use crate::types::{
    Action, ActionRequest, ActionResult, ActionsRequest, Answers, Check, CheckRequest, Create,
    ErrorBody, ErrorCode, FileText, LogEvent, Move, Place, Problem, Remove, Save, Suggestion,
    UnitDetails, UnitName, problems,
};

/// How much of the past a log begins with.
const LINES: u32 = 500;

/// How long an answer may take. Proxies and browsers give up on longer ones,
/// and a start can take many minutes if podman downloads the image.
const PATIENCE: Duration = Duration::from_secs(45);

/// How many units of a machine to start or stop at the same time. More would
/// flood both the machine and the connection to its systemd.
const AT_ONCE: usize = 8;

pub(crate) type Address = Path<(String, String)>;

/// The unit as it was last seen, also when its machine is offline.
pub(crate) fn find(
    app: &App,
    address: &Address,
) -> Result<(Arc<Machine>, Arc<LiveUnit>), ApiError> {
    let Path((machine, file)) = address;
    let found = app.machines.find(machine)?;
    let snapshot = found.snapshot();
    let mut units = snapshot.units.values();
    let unit = units
        .find(|live| live.unit.name.as_str() == file)
        .ok_or_else(|| {
            let message = format!("there is no {file} on {machine}");
            ApiError::new(ErrorCode::NotFound, message)
        })?;
    Ok((found, unit.clone()))
}

pub(crate) async fn unit(
    State(app): State<Arc<App>>,
    address: Address,
) -> Result<impl IntoResponse, ApiError> {
    let (machine, live) = find(&app, &address)?;
    let snapshot = machine.snapshot();
    let used = references(&live.whole);
    let others = snapshot.units.values().map(|other| &other.whole);
    let details = UnitDetails {
        file: FileText::from(&live.unit.file),
        uses: others
            .filter(|other| used.iter().any(|r| r.is_to(other)))
            .map(|other| other.name.to_string())
            .collect(),
        used_by: users(&snapshot, &live.whole),
        drop_ins: drop_ins(&snapshot, &live),
        own: own(&snapshot, &live)
            .iter()
            .map(FilePath::to_string)
            .collect(),
    };
    // It can hold passwords, so no browser should keep it.
    let headers = [(header::CACHE_CONTROL, "no-store")];
    Ok((headers, axum::Json(details)))
}

/// The container's quadlet with or without a line that says it answers on a port.
/// It's for the editor: nothing is written before someone has seen it.
pub(crate) async fn answers(
    State(app): State<Arc<App>>,
    address: Address,
    Json(wanted): Json<Answers>,
) -> Result<impl IntoResponse, ApiError> {
    let (_, live) = find(&app, &address)?;
    let headers = [(header::CACHE_CONTROL, "no-store")];
    Ok((headers, axum::Json(suggest(&live, &wanted)?)))
}

fn suggest(live: &LiveUnit, wanted: &Answers) -> Result<Suggestion, ApiError> {
    let Answers { port, answers } = wanted;
    let file = &live.unit.name;
    if file.kind() != UnitKind::Container {
        return Err(bad("only a container can answer on a port".to_string()));
    }
    let port = Port::parse(port.trim())
        .filter(|port| port.range.start > 0)
        .ok_or_else(|| bad(format!("\"{port}\" isn't a port")))?;
    let mut unit = Unit::clone(&live.unit);
    if !declare(&mut unit, port, *answers).map_err(not_edited)? {
        return Err(bad(match answers {
            true => format!("{file} says so already"),
            false => format!("{file} doesn't say so itself: look in its drop-ins"),
        }));
    }
    let FileText { text, hash, .. } = FileText::from(&live.unit.file);
    Ok(Suggestion {
        text,
        hash,
        suggested: unit.file.to_string(),
    })
}

/// The files of the quadlets that need this one.
fn users(snapshot: &Snapshot, unit: &Unit) -> Vec<String> {
    let units = snapshot.units.values().map(|other| &*other.whole);
    units
        .filter(|other| other.name != unit.name)
        .filter(|other| references(other).iter().any(|r| r.is_to(unit)))
        .map(|other| other.name.to_string())
        .collect()
}

/// An empty quadlet, if there can be a new one of that name in that folder.
fn new_unit(snapshot: &Snapshot, file: &str, folder: &str) -> Result<Unit, ApiError> {
    let name = FileName::parse(file).map_err(invalid)?;
    let name = FileName::new(name.stem(), name.kind()).map_err(invalid)?;
    if let Some(live) = snapshot.units.get(&name) {
        return Err(already_there(FilePath::of(&live.unit).as_str()));
    }
    Ok(Unit {
        name,
        folder: folder_for(snapshot, folder)?,
        file: QuadletFile::default(),
    })
}

/// Where the unit's file would be in that folder.
fn moved(snapshot: &Snapshot, unit: &Unit, folder: &str) -> Result<FilePath, ApiError> {
    let to = Unit {
        folder: folder_for(snapshot, folder)?,
        ..unit.clone()
    };
    if to.folder == unit.folder {
        return Err(already_there(FilePath::of(unit).as_str()));
    }
    Ok(FilePath::of(&to))
}

/// One that is there can have any name. A new one has to be easy to type.
fn folder_for(snapshot: &Snapshot, folder: &str) -> Result<FolderPath, ApiError> {
    let mut there = snapshot.folder.folders.iter();
    match there.find(|f| f.as_str() == folder) {
        Some(folder) => Ok(folder.clone()),
        None => FolderPath::new(folder).map_err(invalid),
    }
}

pub(crate) fn invalid(name: InvalidName) -> ApiError {
    ApiError::new(ErrorCode::BadRequest, name.to_string())
}

pub(crate) fn already_there(path: &str) -> ApiError {
    ApiError::new(ErrorCode::Exists, format!("{path} exists already"))
}

pub(crate) fn revision(hash: &str) -> Result<Revision, ApiError> {
    let invalid = || ApiError::new(ErrorCode::BadRequest, "that isn't a hash");
    Revision::parse(hash).ok_or_else(invalid)
}

/// Tries a text without writing it.
pub(crate) async fn check(
    State(app): State<Arc<App>>,
    address: Address,
    Json(CheckRequest { text, place }): Json<CheckRequest>,
) -> Result<axum::Json<Check>, ApiError> {
    let Path((machine, name)) = &address;
    let snapshot = app.machines.find(machine)?.snapshot();
    let existing = || find(&app, &address).map(|(_, live)| FilePath::of(&live.unit));
    let mut along = Vec::new();
    let (old, new) = match &place {
        Place::Here => (None, existing()?),
        Place::MovedTo(folder) => {
            let (_, live) = find(&app, &address)?;
            let to = moved(&snapshot, &live.unit, folder)?;
            along = own_at(&snapshot, &live, &to);
            (Some(existing()?), to)
        }
        Place::NewIn(folder) => (None, FilePath::of(&new_unit(&snapshot, name, folder)?)),
    };
    let file = match readable(&text) {
        Ok(file) => file,
        // It can't be saved anyway, and this is known at once.
        Err(problems) => {
            let check = Check {
                problems,
                ..Check::default()
            };
            return Ok(axum::Json(check));
        }
    };
    let changes: Vec<_> = old
        .map(|path| (path, None))
        .into_iter()
        .chain([(new, Some(text))])
        .chain(along.iter().flat_map(|(from, to)| {
            let text = snapshot.folder.drop_ins.get(from).cloned();
            text.map(|text| [(from.clone(), None), (to.clone(), Some(text))])
                .into_iter()
                .flatten()
        }))
        .collect();
    let along: Vec<_> = along
        .iter()
        .map(|(from, to)| (from.to_string(), to.to_string()))
        .collect();
    let machine = app.machines.find(machine)?;
    let check = machine.files()?.check_moved(&changes, &along).await?;
    Ok(axum::Json(Check::new(&file, check)))
}

/// Writes the file, unless it isn't the one that was edited any more, and has
/// systemd read it. Restarts nothing. What podman rejects is written all the
/// same, except if that would take the folder's other quadlets with it.
pub(crate) async fn save(
    State(app): State<Arc<App>>,
    address: Address,
    Json(Save {
        text,
        hash,
        message,
    }): Json<Save>,
) -> Result<Response, ApiError> {
    let (_, live) = find(&app, &address)?;
    readable(&text).map_err(unreadable)?;
    let based_on = revision(&hash)?;
    let path = FilePath::of(&live.unit);
    let Path((machine, _)) = address;
    if let Some(message) = message {
        let source = source(&app, &machine, &path)?;
        let written = Change::Write {
            path: source.path(&path)?,
            based_on: Some(based_on),
            text,
        };
        return commit(&app, machine, source, vec![written], message).await;
    }
    let done = change(
        &app.clone(),
        machine.clone(),
        "save",
        path.to_string(),
        async move {
            let machine = app.machines.find(&machine)?;
            Ok(machine.save(&path, &text, Some(&based_on)).await?)
        },
    )
    .await?;
    Ok(done.into_response())
}

/// Writes a new quadlet, under the same rules as [`save`]. Starts nothing.
pub(crate) async fn create(
    State(app): State<Arc<App>>,
    Path(machine): Path<String>,
    Json(Create {
        file,
        folder,
        text,
        message,
    }): Json<Create>,
) -> Result<Response, ApiError> {
    let snapshot = app.machines.find(&machine)?.snapshot();
    let mut unit = new_unit(&snapshot, &file, &folder)?;
    unit.file = readable(&text).map_err(unreadable)?;
    // Two files can make the same service, `web.container` and `web.kube` for
    // instance. Podman then uses only one of them.
    let service = unit.service();
    if let Some(other) = snapshot.units.values().find(|o| o.service == service) {
        let message = format!("{} already makes {service}", other.unit.name);
        return Err(ApiError::new(ErrorCode::Exists, message));
    }
    let path = FilePath::of(&unit);
    if let Some(message) = message {
        let source = source(&app, &machine, &path)?;
        let written = Change::Write {
            path: source.path(&path)?,
            based_on: None,
            text,
        };
        return commit(&app, machine, source, vec![written], message).await;
    }
    let done = change(
        &app.clone(),
        machine.clone(),
        "create",
        path.to_string(),
        async move {
            let machine = app.machines.find(&machine)?;
            match machine.save(&path, &text, None).await {
                // It wasn't in the snapshot: too new, or not text.
                Err(ChangeError::Write(WriteError::Conflict { .. })) => {
                    Err(already_there(&path.to_string()))
                }
                done => Ok(done?),
            }
        },
    )
    .await?;
    Ok(done.into_response())
}

/// Puts the file into another folder, with those that are only about it. What it
/// runs isn't touched.
pub(crate) async fn relocate(
    State(app): State<Arc<App>>,
    address: Address,
    Json(Move {
        folder,
        hash,
        message,
    }): Json<Move>,
) -> Result<Response, ApiError> {
    let (machine, live) = find(&app, &address)?;
    let snapshot = machine.snapshot();
    let to = moved(&snapshot, &live.unit, &folder)?;
    let along = own_at(&snapshot, &live, &to);
    let based_on = revision(&hash)?;
    let path = FilePath::of(&live.unit);
    let Path((machine, _)) = address;
    if let Some(message) = message {
        let source = source(&app, &machine, &path)?;
        let all = [((path, to), Some(based_on))].into_iter();
        let all = all.chain(along.into_iter().map(|one| (one, None)));
        let moves = all.map(|((from, to), based_on)| {
            Ok(Change::Move {
                from: source.path(&from)?,
                to: source.path(&to)?,
                based_on,
            })
        });
        let moves = moves.collect::<Result<_, ApiError>>()?;
        return commit(&app, machine, source, moves, message).await;
    }
    let done = change(
        &app.clone(),
        machine.clone(),
        "move",
        format!("{path} to {to}"),
        async move {
            let machine = app.machines.find(&machine)?;
            Ok(machine.move_to(&path, &to, &based_on, &along).await?)
        },
    )
    .await?;
    Ok(done.into_response())
}

/// Stops the service and removes the file, unless another quadlet needs it.
pub(crate) async fn remove(
    State(app): State<Arc<App>>,
    address: Address,
    Json(Remove {
        hash,
        own: with,
        message,
    }): Json<Remove>,
) -> Result<Response, ApiError> {
    let (machine, live) = find(&app, &address)?;
    let snapshot = machine.snapshot();
    let users = users(&snapshot, &live.whole);
    if !users.is_empty() {
        let message = format!("{} is used by {}", live.unit.name, users.join(", "));
        return Err(ApiError::new(ErrorCode::InUse, message));
    }
    let based_on = revision(&hash)?;
    let path = FilePath::of(&live.unit);
    let along = match with {
        true => own(&snapshot, &live),
        false => Vec::new(),
    };
    let Path((machine, _)) = address;
    if let Some(message) = message {
        let source = source(&app, &machine, &path)?;
        let all = [(path, Some(based_on))].into_iter();
        // What isn't in the repository stays on the machine.
        let all = all.chain(along.into_iter().map(|one| (one, None)));
        let all = all.map(|(path, based_on)| {
            Ok(Change::Remove {
                path: source.path(&path)?,
                based_on,
            })
        });
        let all = all.collect::<Result<_, ApiError>>()?;
        return commit(&app, machine, source, all, message).await;
    }
    let done = change(
        &app.clone(),
        machine.clone(),
        "remove",
        path.to_string(),
        async move {
            let machine = app.machines.find(&machine)?;
            Ok(machine.remove(&live, &based_on, &along).await?)
        },
    )
    .await?;
    Ok(done.into_response())
}

/// Does the work in a task of its own, so that it's also finished if the browser
/// goes away. If it takes too long the answer is 202, and the event stream shows
/// how it goes on.
pub(crate) async fn change(
    app: &App,
    machine: String,
    what: &'static str,
    file: String,
    work: impl Future<Output = Result<(), ApiError>> + Send + 'static,
) -> Result<StatusCode, ApiError> {
    let working = tokio::spawn(async move {
        let done = work.await;
        match &done {
            Ok(()) => tracing::info!(%machine, %file, "{what}: done"),
            Err(why) => tracing::warn!(%machine, %file, why = why.message(), "{what}: didn't work"),
        }
        done
    });
    tokio::select! {
        done = working => {
            done.map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))??;
            Ok(StatusCode::NO_CONTENT)
        }
        () = tokio::time::sleep(PATIENCE) => Ok(StatusCode::ACCEPTED),
        () = app.shutdown.cancelled() => Ok(StatusCode::ACCEPTED),
    }
}

/// Or else what keeps podman from reading it.
pub(crate) fn readable(text: &str) -> Result<QuadletFile, Vec<Problem>> {
    no_zero_byte(text)?;
    let file = QuadletFile::parse(text);
    let problems = problems(&file);
    if problems.is_empty() {
        Ok(file)
    } else {
        Err(problems)
    }
}

/// It would be left out on the way to the machine.
pub(crate) fn no_zero_byte(text: &str) -> Result<(), Vec<Problem>> {
    let Some(at) = text.find('\0') else {
        return Ok(());
    };
    let line = text[..at].matches('\n').count() + 1;
    let message = "a file can't have a zero byte".to_string();
    Err(vec![Problem { line, message }])
}

pub(crate) fn unreadable(problems: Vec<Problem>) -> ApiError {
    let first = problems.first();
    let message = first.map(|p| format!("line {}: {}", p.line, p.message));
    ApiError::new(ErrorCode::Unreadable, message.unwrap_or_default())
}

/// Answers when it's over: 204 if the unit is then as asked. If it takes too
/// long the answer is 202, and the event stream shows how it goes on.
pub(crate) async fn act(
    State(app): State<Arc<App>>,
    Path((machine, file)): Address,
    Json(ActionRequest { action }): Json<ActionRequest>,
) -> Result<StatusCode, ApiError> {
    let shutdown = app.shutdown.clone();
    // By itself, so that it's also finished if the browser goes away.
    let acting = tokio::spawn(act_on(app, UnitName { machine, file }, action));
    tokio::select! {
        done = acting => {
            done.map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))??;
            Ok(StatusCode::NO_CONTENT)
        }
        () = tokio::time::sleep(PATIENCE) => Ok(StatusCode::ACCEPTED),
        () = shutdown.cancelled() => Ok(StatusCode::ACCEPTED),
    }
}

/// The same action on several units. An event stream says for each of them how
/// it went as soon as that is known, and ends after the last one. All of it is
/// also finished if the browser goes away.
pub(crate) async fn act_on_all(
    State(app): State<Arc<App>>,
    Extension(session): Extension<Arc<Session>>,
    Json(ActionsRequest { action, units }): Json<ActionsRequest>,
) -> Response {
    let mut by_machine: BTreeMap<String, BTreeSet<UnitName>> = BTreeMap::new();
    for unit in units {
        let machine = by_machine.entry(unit.machine.clone()).or_default();
        machine.insert(unit);
    }
    let (send, receive) = mpsc::unbounded_channel();
    for units in by_machine.into_values() {
        let (app, send) = (app.clone(), send.clone());
        tokio::spawn(async move {
            let results = stream::iter(units)
                .map(async |unit| {
                    let done = act_on(app.clone(), unit.clone(), action).await;
                    let problem = done.err().map(ErrorBody::from);
                    ActionResult { unit, problem }
                })
                .buffer_unordered(AT_ONCE);
            let mut results = std::pin::pin!(results);
            while let Some(result) = results.next().await {
                // Nobody may be listening any more.
                let _ = send.send(result);
            }
        });
    }
    drop(send);
    let results = stream::unfold(receive, async |mut receive| {
        Some((receive.recv().await?, receive))
    });
    respond(&app, session, results)
}

/// Comes back when it's over. Fails if the unit isn't well then.
async fn act_on(app: Arc<App>, unit: UnitName, action: Action) -> Result<(), ApiError> {
    let UnitName { machine, file } = unit;
    let address = Path((machine, file));
    let (found, live) = find(&app, &address)?;
    let systemd = found.systemd()?;
    let Path((machine, file)) = address;
    tracing::info!(%machine, %file, ?action, "asked for");
    let done = match systemd.act(&live.service, action.into()).await {
        Ok(Outcome { problem: None, .. }) => Ok(()),
        Ok(Outcome {
            problem: Some(problem),
            ..
        }) => Err(ApiError::new(ErrorCode::UnitFailed, problem)),
        Err(why) => Err(why.into()),
    };
    if let Err(why) = &done {
        tracing::warn!(%machine, %file, ?action, problem = why.message(), "didn't work");
    }
    done
}

/// The end of the log, then every new line. A browser can't read the answer
/// if a stream is refused, so what goes wrong is said in the stream.
pub(crate) async fn logs(
    State(app): State<Arc<App>>,
    Extension(session): Extension<Arc<Session>>,
    address: Address,
) -> Result<impl IntoResponse, ApiError> {
    let (machine, unit) = find(&app, &address)?;
    let logs = async { machine.transport()?.follow_logs(&unit.service, LINES).await };
    let events = match logs.await {
        Ok(logs) => batches(lines(logs)).left_stream(),
        Err(why) => stream::iter([LogEvent::failed(&why)]).right_stream(),
    };
    Ok(respond(&app, session, events))
}

fn lines(logs: Logs) -> impl Stream<Item = Result<journal::LogLine>> {
    stream::unfold(logs, async |mut logs| {
        Some((logs.next().await.transpose()?, logs))
    })
}

/// Lines that are there at the same time go together: the page would otherwise
/// be drawn anew for each.
fn batches(lines: impl Stream<Item = Result<journal::LogLine>>) -> impl Stream<Item = LogEvent> {
    let ended = stream::iter([LogEvent::Failed {
        message: "the log ended".to_string(),
    }]);
    let events = lines.ready_chunks(LINES as usize).flat_map(|chunk| {
        let (mut lines, mut failed) = (Vec::new(), None);
        for line in chunk {
            match line {
                Ok(line) => lines.push(line.into()),
                Err(why) => failed = Some(LogEvent::failed(&why)),
            }
        }
        let lines = (!lines.is_empty()).then_some(LogEvent::Lines { lines });
        stream::iter(lines.into_iter().chain(failed))
    });
    // The page stops at the first failure, so only that one counts.
    events.chain(ended)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::snapshot;

    #[test]
    fn who_needs_a_quadlet() {
        let s = snapshot(&[
            ("", "data.volume", "[Volume]\n"),
            ("a", "one.container", "[Container]\nVolume=data.volume:/x\n"),
            (
                "b",
                "two.container",
                "[Container]\nVolume=systemd-data:/x\n",
            ),
            (
                "b",
                "three.container",
                "[Container]\nVolume=/data.volume:/x\n",
            ),
        ]);
        let of = |name: &str| users(&s, &s.units[&FileName::parse(name).unwrap()].whole);
        assert_eq!(of("data.volume"), ["one.container", "two.container"]);
        assert!(of("one.container").is_empty());
    }

    #[test]
    fn who_answers_is_only_suggested() {
        let app = "[Container]\nPod=p.pod\n";
        let says = "[Container]\nExposeHostPort=443\n";
        let s = snapshot(&[
            ("", "app.container", app),
            ("", "app.container.d/a.conf", says),
            ("", "p.pod", "[Pod]\nPublishPort=8080:80\n"),
        ]);
        let ask = |file: &str, port: &str, answers| {
            let live = &s.units[&FileName::parse(file).unwrap()];
            let port = port.to_string();
            suggest(live, &Answers { port, answers }).map_err(|e| e.message().to_string())
        };
        let found = ask("app.container", " 53/udp ", true).unwrap();
        assert_eq!(found.text, app);
        assert_eq!(found.hash, Revision::of(app).as_str());
        let line = "ExposeHostPort=53/udp\n";
        assert_eq!(found.suggested, format!("{app}{line}"));
        for (file, port, answers) in [
            ("p.pod", "80", true),
            ("app.container", "http", true),
            ("app.container", "0", true),
            ("app.container", "443", false),
        ] {
            assert!(ask(file, port, answers).is_err(), "{file} {port}");
        }
    }

    #[test]
    fn where_a_quadlet_can_go() {
        let s = snapshot(&[("my media", "web.container", "[Container]\n")]);
        let new = |file: &str, folder: &str| match new_unit(&s, file, folder) {
            Ok(unit) => FilePath::of(&unit).to_string(),
            Err(e) => e.message().to_string(),
        };
        assert_eq!(new("db.container", "a/b"), "a/b/db.container");
        assert_eq!(new("db.container", ""), "db.container");
        // Not a name sooth would choose, but it's there.
        assert_eq!(new("db.container", "my media"), "my media/db.container");
        let there = "my media/web.container exists already";
        assert_eq!(new("web.container", ""), there);
        for (file, folder) in [
            ("db", ""),
            ("a b.container", ""),
            ("../db.container", ""),
            ("db.container", "../x"),
            ("db.container", "web.container.d"),
            ("db.container", "your media"),
        ] {
            assert!(new_unit(&s, file, folder).is_err(), "{file} {folder}");
        }

        let web = &s.units[&FileName::parse("web.container").unwrap()].unit;
        let to = |folder: &str| moved(&s, web, folder).map(|p| p.to_string());
        assert_eq!(to("").unwrap(), "web.container");
        assert_eq!(to("my media").unwrap_err().message(), there);
    }

    #[test]
    fn what_podman_cant_read_is_refused() {
        let lines = |text| {
            let problems = readable(text).unwrap_err();
            problems.iter().map(|p| p.line).collect::<Vec<_>>()
        };
        assert!(readable("[Container]\nNoSuchKey=1\n").is_ok());
        assert_eq!(lines("[Container]\nImage=a\nnonsense\n[Unit\n"), [3, 4]);
        // It would be left out on the way to the machine.
        assert_eq!(lines("[Container]\nImage=a\0b\n"), [2]);
    }

    #[tokio::test]
    async fn lines_come_together_and_then_the_reason_it_ended() {
        let line = |message: &str| journal::LogLine {
            time: 1_700_000_000_123_456,
            run: Some("r1".to_string()),
            program: "web".to_string(),
            message: message.to_string(),
        };
        let given = [Ok(line("a")), Ok(line("b")), Err(host::Error::Offline)];
        let events: Vec<_> = batches(stream::iter(given)).collect().await;
        let events = serde_json::to_value(events).unwrap();
        assert_eq!(events[0]["type"], "lines");
        assert_eq!(events[0]["lines"].as_array().unwrap().len(), 2);
        assert_eq!(events[0]["lines"][1]["message"], "b");
        assert_eq!(events[0]["lines"][1]["time"], 1_700_000_000_123_u64);
        assert_eq!(events[1]["type"], "failed");
        assert_eq!(events[1]["message"], host::Error::Offline.to_string());
    }
}
