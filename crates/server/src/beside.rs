//! The files beside a quadlet: its drop-ins and env files.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use host::ChangeError;
use host::env::{Content, beside};
use host::files::{FilePath, Revision, WriteError};
use host::model::{LiveUnit, Snapshot};
use quadlet::{EditError, FileName, FolderPath, QuadletFile, UnitKind, dropins, env};

use crate::App;
use crate::api::Json;
use crate::commits::{commit, source};
use crate::error::ApiError;
use crate::repos::Change;
use crate::types::{
    AddEnv, Check, CheckFile, DropIn, EnvFile, EnvFiles, ErrorCode, FileText, MachineDefault,
    Problem, RemoveEnv, RemoveFile, SaveFile, said,
};
use crate::units::{
    Address, already_there, change, find, invalid, no_zero_byte, readable, revision, unreadable,
};

/// With their texts, for whoever looks at the unit.
pub(crate) fn drop_ins(snapshot: &Snapshot, live: &LiveUnit) -> Vec<DropIn> {
    let only_its = format!("{}.d", live.unit.name);
    let all = live.drop_ins.iter().filter_map(|path| {
        let text = snapshot.folder.drop_ins.get(path)?;
        Some(DropIn {
            path: path.to_string(),
            file: FileText::from(&QuadletFile::parse(text)),
            shared: path.folder().rsplit('/').next() != Some(&only_its),
        })
    });
    all.collect()
}

/// The drop-ins that are about many quadlets of a machine.
pub(crate) async fn defaults(
    State(app): State<Arc<App>>,
    Path(machine): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let snapshot = app.machines.find(&machine)?.snapshot();
    // They can hold passwords, so no browser should keep them.
    let headers = [(header::CACHE_CONTROL, "no-store")];
    Ok((headers, axum::Json(all_defaults(&snapshot))))
}

fn all_defaults(snapshot: &Snapshot) -> Vec<MachineDefault> {
    let all = snapshot.folder.drop_ins.iter().filter_map(|(path, text)| {
        let (kind, beginning) = dropins::common(path.folder())?;
        Some(MachineDefault {
            path: path.to_string(),
            kind: kind.into(),
            beginning: beginning.to_string(),
            file: FileText::from(&QuadletFile::parse(text)),
        })
    });
    all.collect()
}

/// The files beside a quadlet that are only about it: its own drop-ins, and the
/// env files that no other one uses. They may be missing.
pub(crate) fn own(snapshot: &Snapshot, live: &LiveUnit) -> Vec<FilePath> {
    let folder = &live.unit.folder;
    let of_drop_ins = format!("{}.d", folder.join(&live.unit.name));
    let drop_ins = snapshot.folder.drop_ins.keys();
    let drop_ins = drop_ins.filter(|path| path.folder() == of_drop_ins);
    let named = env::files(&live.whole);
    let named = named.iter().filter_map(|file| beside(folder, file));
    // A quadlet can only be named by mistake, and isn't its own.
    let env_files = named
        .filter(|path| !path.is_quadlet() && !path.is_drop_in())
        .filter(|path| env_users(snapshot, live, path).is_empty());
    drop_ins.cloned().chain(env_files).collect()
}

/// The same, each with where it goes if the quadlet moves to `to`.
pub(crate) fn own_at(
    snapshot: &Snapshot,
    live: &LiveUnit,
    to: &FilePath,
) -> Vec<(FilePath, FilePath)> {
    let from = live.unit.folder.as_str();
    let all = own(snapshot, live).into_iter().filter_map(|path| {
        let rest = path.as_str().strip_prefix(from)?.trim_start_matches('/');
        let there = match to.folder() {
            "" => rest.to_string(),
            folder => format!("{folder}/{rest}"),
        };
        Some((path.clone(), FilePath::parse(&there)?))
    });
    all.collect()
}

/// The other containers that use an env file. In doubt they do: whether an odd
/// path leads there is only known on the machine.
fn env_users(snapshot: &Snapshot, live: &LiveUnit, path: &FilePath) -> Vec<String> {
    let leads_there = |folder: &FolderPath, file: &str| match beside(folder, file) {
        Some(other) => other == *path,
        None if file.contains("..") => file.ends_with(path.name()),
        None => file.ends_with(&format!("/{path}")),
    };
    let others = snapshot.units.values().map(|other| &other.whole);
    others
        .filter(|other| other.name != live.unit.name)
        .filter(|other| {
            let mut files = env::files(other).into_iter();
            files.any(|file| leads_there(&other.folder, &file))
        })
        .map(|other| other.name.to_string())
        .collect()
}

/// Read when asked for, and not kept: nothing else needs them.
pub(crate) async fn env(
    State(app): State<Arc<App>>,
    address: Address,
) -> Result<impl IntoResponse, ApiError> {
    let (machine, live) = find(&app, &address)?;
    let snapshot = machine.snapshot();
    let written = env::files(&live.whole);
    let own = env::files(&live.unit);
    let folder = &live.unit.folder;
    let new = new_env(&live)?;
    let asked = written.iter().cloned().chain([format!("./{}", new.name())]);
    let asked: Vec<_> = asked.map(|file| (folder.clone(), file)).collect();
    let mut found = machine.files()?.env_files(&asked).await?;
    let there = found.pop().is_some_and(|f| f.content != Content::Missing);
    let files = written.into_iter().zip(found).map(|(written, found)| {
        let users = found.path.as_ref().map(|p| env_users(&snapshot, &live, p));
        EnvFile {
            in_quadlet: own.contains(&written),
            written,
            used_by: users.unwrap_or_default(),
            path: found.path.as_ref().map(FilePath::to_string),
            place: found.place,
            missing: found.content == Content::Missing,
            file: match found.content {
                Content::Text(text) => Some(FileText::env(text)),
                Content::Missing | Content::Other => None,
            },
        }
    });
    let answer = EnvFiles {
        files: files.collect(),
        quadlet: Revision::of(&live.unit.file.to_string())
            .as_str()
            .to_string(),
        new: match live.unit.file.problems().is_empty() {
            true => Some(new.to_string()),
            false => None,
        },
        there,
    };
    // They can hold passwords, so no browser should keep them.
    let headers = [(header::CACHE_CONTROL, "no-store")];
    Ok((headers, axum::Json(answer)))
}

/// `web.env` for `web.container`.
fn new_env(live: &LiveUnit) -> Result<FilePath, ApiError> {
    let name = format!("{}.env", live.unit.name.stem());
    let path = match live.unit.folder.as_str() {
        "" => name,
        folder => format!("{folder}/{name}"),
    };
    FilePath::parse(&path).ok_or_else(|| bad(format!("{path} isn't inside the quadlet folder")))
}

pub(crate) fn bad(message: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::BadRequest, message)
}

/// The quadlet's file to edit, if it's still the one that was looked at.
fn edited(live: &LiveUnit, based_on: &Revision) -> Result<QuadletFile, ApiError> {
    let text = live.unit.file.to_string();
    if Revision::of(&text) == *based_on {
        return Ok(live.unit.file.clone());
    }
    Err(ChangeError::from(WriteError::Conflict {
        current: Some(text),
    })
    .into())
}

pub(crate) fn not_edited(why: EditError) -> ApiError {
    ApiError::new(ErrorCode::Unreadable, why.to_string())
}

/// Writes a container's first env file, next to it, and names it in the quadlet.
pub(crate) async fn add_env(
    State(app): State<Arc<App>>,
    address: Address,
    Json(AddEnv { text, hash }): Json<AddEnv>,
) -> Result<StatusCode, ApiError> {
    let (_, live) = find(&app, &address)?;
    if live.unit.kind() != UnitKind::Container {
        return Err(bad("only containers have env files".to_string()));
    }
    readable_env(&text).map_err(unreadable)?;
    let based_on = revision(&hash)?;
    let mut file = edited(&live, &based_on)?;
    let path = new_env(&live)?;
    let added = file.add_env_file(&format!("./{}", path.name()));
    added.map_err(not_edited)?;
    let quadlet = FilePath::of(&live.unit);
    let Path((machine, _)) = address;
    let what = path.to_string();
    let work = {
        let (app, machine) = (app.clone(), machine.clone());
        async move {
            let machine = app.machines.find(&machine)?;
            // First, so that the quadlet never names a file that isn't there.
            create(&machine, &path, &text).await?;
            let file = file.to_string();
            match machine.save(&quadlet, &file, Some(&based_on)).await {
                // Nothing uses it then.
                Err(why @ ChangeError::Write(_)) => {
                    let _ = machine.remove_beside(&path, &Revision::of(&text)).await;
                    Err(why.into())
                }
                done => Ok(done?),
            }
        }
    };
    change(&app, machine, "create", what, work).await
}

async fn create(machine: &host::Machine, path: &FilePath, text: &str) -> Result<(), ApiError> {
    match machine.save(path, text, None).await {
        Err(ChangeError::Write(WriteError::Conflict { .. })) => Err(already_there(path.as_str())),
        done => Ok(done?),
    }
}

/// Takes the line for an env file out of the quadlet, and removes the file if
/// nothing else uses it.
pub(crate) async fn remove_env(
    State(app): State<Arc<App>>,
    address: Address,
    Json(RemoveEnv {
        written,
        hash,
        quadlet,
    }): Json<RemoveEnv>,
) -> Result<StatusCode, ApiError> {
    let (machine, live) = find(&app, &address)?;
    let based_on = revision(&quadlet)?;
    let mut file = edited(&live, &based_on)?;
    if !file.remove_env_file(&written).map_err(not_edited)? {
        let message = format!("{} has no line of its own for {written}", live.unit.name);
        return Err(bad(message));
    }
    let asked = [(live.unit.folder.clone(), written)];
    let found = machine.files()?.env_files(&asked).await?;
    let path = found.into_iter().find_map(|found| found.path);
    let snapshot = machine.snapshot();
    // One that nobody looked at stays.
    let hash = hash.map(|hash| revision(&hash)).transpose()?;
    let unused = path
        .filter(|path| !path.is_quadlet() && env_users(&snapshot, &live, path).is_empty())
        .zip(hash);
    let quadlet = FilePath::of(&live.unit);
    let what = asked.map(|(_, written)| written).concat();
    let Path((machine, _)) = address;
    let work = {
        let (app, machine) = (app.clone(), machine.clone());
        async move {
            let machine = app.machines.find(&machine)?;
            machine
                .save(&quadlet, &file.to_string(), Some(&based_on))
                .await?;
            if let Some((path, hash)) = unused {
                let removed = machine.remove_beside(&path, &hash).await;
                removed.map_err(of_env)?;
            }
            Ok(())
        }
    };
    change(&app, machine, "remove env file", what, work).await
}

/// A path that isn't a quadlet's: those have routes of their own.
fn path_beside(path: &str) -> Result<FilePath, ApiError> {
    let parsed = FilePath::parse(path).filter(|path| !path.is_quadlet());
    parsed.ok_or_else(|| bad(format!("{path} isn't a drop-in or an env file")))
}

/// Whether there can be a new file: a drop-in for a quadlet that is there or for
/// all of a kind, or an env file that a container is missing.
fn can_be_new(snapshot: &Snapshot, path: &FilePath) -> Result<(), ApiError> {
    if snapshot.folder.drop_ins.contains_key(path) {
        return Err(already_there(path.as_str()));
    }
    let mut units = snapshot.units.values();
    if !path.is_drop_in() {
        let mut named = units.flat_map(|live| {
            let files = env::files(&live.whole).into_iter();
            files.filter_map(|file| beside(&live.unit.folder, &file))
        });
        return match named.any(|named| named == *path) {
            true => Ok(()),
            false => Err(bad(format!("no container uses {path}"))),
        };
    }
    // Podman would look in any folder, but there it seems to be about that one.
    let of_all = UnitKind::ALL.map(|kind| format!("{}.d", kind.extension()));
    let of_one = |live: &LiveUnit| format!("{}.d", live.unit.folder.join(&live.unit.name));
    if !of_all.iter().any(|folder| folder == path.folder())
        && !units.any(|live| path.folder() == of_one(live))
    {
        return Err(bad(format!("there is no quadlet for {path}")));
    }
    // The same rules as for a new quadlet, whose kind doesn't matter here.
    let stem = path.name().trim_end_matches(".conf");
    FileName::new(stem, UnitKind::Container)
        .map(|_| ())
        .map_err(invalid)
}

fn readable_env(text: &str) -> Result<(), Vec<Problem>> {
    no_zero_byte(text)?;
    let problems = said(env::problems(text));
    problems.is_empty().then_some(()).ok_or(problems)
}

/// Tries a drop-in with podman. In an env file there is little it could mind.
pub(crate) async fn check(
    State(app): State<Arc<App>>,
    Path(machine): Path<String>,
    Json(CheckFile { path, text, new }): Json<CheckFile>,
) -> Result<axum::Json<Check>, ApiError> {
    let machine = app.machines.find(&machine)?;
    let path = path_beside(&path)?;
    if new {
        can_be_new(&machine.snapshot(), &path)?;
    }
    let problems = |problems| {
        let check = Check {
            problems,
            ..Check::default()
        };
        Ok(axum::Json(check))
    };
    if !path.is_drop_in() {
        return problems(readable_env(&text).err().unwrap_or_default());
    }
    let file = match readable(&text) {
        Ok(file) => file,
        Err(found) => return problems(found),
    };
    let check = machine.files()?.check(&[(path, Some(text))]).await?;
    Ok(axum::Json(Check::new(&file, check)))
}

/// Writes a drop-in or an env file, under the same rules as a quadlet.
pub(crate) async fn save(
    State(app): State<Arc<App>>,
    Path(machine): Path<String>,
    Json(SaveFile {
        path,
        text,
        hash,
        message,
    }): Json<SaveFile>,
) -> Result<Response, ApiError> {
    let path = path_beside(&path)?;
    if path.is_drop_in() {
        readable(&text).map(|_| ()).map_err(unreadable)?;
    } else {
        readable_env(&text).map_err(unreadable)?;
    }
    let based_on = hash.map(|hash| revision(&hash)).transpose()?;
    if based_on.is_none() {
        can_be_new(&app.machines.find(&machine)?.snapshot(), &path)?;
    }
    if let Some(message) = message {
        let source = source(&app, &machine, &path)?;
        let written = Change::Write {
            path: source.path(&path)?,
            based_on,
            text,
        };
        return commit(&app, machine, source, vec![written], message).await;
    }
    let what = path.to_string();
    let work = {
        let (app, machine) = (app.clone(), machine.clone());
        async move {
            let machine = app.machines.find(&machine)?;
            match &based_on {
                None => create(&machine, &path, &text).await,
                Some(_) => match machine.save(&path, &text, based_on.as_ref()).await {
                    Err(why) if !path.is_drop_in() => Err(of_env(why)),
                    done => Ok(done?),
                },
            }
        }
    };
    let done = change(&app, machine, "save", what, work).await?;
    Ok(done.into_response())
}

/// Env files have other rules for what can't be read.
fn of_env(why: ChangeError) -> ApiError {
    let message = why.to_string();
    match why {
        ChangeError::Write(WriteError::Conflict { current }) => {
            ApiError::conflict(message, current.map(FileText::env))
        }
        why => why.into(),
    }
}

/// Removes a drop-in. An env file goes with [`remove_env`]: the container
/// couldn't start any more if only the file did.
pub(crate) async fn remove(
    State(app): State<Arc<App>>,
    Path(machine): Path<String>,
    Json(RemoveFile {
        path,
        hash,
        message,
    }): Json<RemoveFile>,
) -> Result<Response, ApiError> {
    let path = path_beside(&path)?;
    if !path.is_drop_in() {
        return Err(bad(format!("{path} isn't a drop-in")));
    }
    let based_on = revision(&hash)?;
    if let Some(message) = message {
        let source = source(&app, &machine, &path)?;
        let removed = Change::Remove {
            path: source.path(&path)?,
            based_on: Some(based_on),
        };
        return commit(&app, machine, source, vec![removed], message).await;
    }
    let what = path.to_string();
    let work = {
        let (app, machine) = (app.clone(), machine.clone());
        async move {
            let machine = app.machines.find(&machine)?;
            Ok(machine.remove_beside(&path, &based_on).await?)
        }
    };
    let done = change(&app, machine, "remove", what, work).await?;
    Ok(done.into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::snapshot;

    const WITH_ENV: &str = "[Container]\nEnvironmentFile=./web.env shared.env\n";

    fn some() -> Snapshot {
        snapshot(&[
            ("m", "web.container", WITH_ENV),
            ("m", "web.container.d/a.conf", "[Container]\n"),
            ("z", "web.container.d/b.conf", "[Container]\n"),
            ("", "container.d/c.conf", "[Container]\n"),
            (
                "",
                "db.container",
                "[Container]\nEnvironmentFile=%h/q/m/shared.env\nEnvironmentFile=gone.env\n",
            ),
        ])
    }

    fn live<'a>(s: &'a Snapshot, name: &str) -> &'a LiveUnit {
        &s.units[&FileName::parse(name).unwrap()]
    }

    #[test]
    fn what_belongs_to_a_quadlet() {
        let s = some();
        let web = live(&s, "web.container");
        let paths: Vec<_> = own(&s, web).iter().map(FilePath::to_string).collect();
        assert_eq!(paths, ["m/web.container.d/a.conf", "m/web.env"]);
        let to = |to: &str| {
            let to = FilePath::parse(to).unwrap();
            let all = own_at(&s, web, &to).into_iter();
            all.map(|(_, to)| to.to_string()).collect::<Vec<_>>()
        };
        assert_eq!(to("web.container"), ["web.container.d/a.conf", "web.env"]);
        assert_eq!(to("a/b/web.container")[1], "a/b/web.env");
        let all = drop_ins(&s, web);
        let all: Vec<_> = all.iter().map(|d| (d.path.as_str(), d.shared)).collect();
        let expected = [
            ("m/web.container.d/a.conf", false),
            ("z/web.container.d/b.conf", false),
            ("container.d/c.conf", true),
        ];
        assert_eq!(all, expected);
    }

    #[test]
    fn what_is_about_many() {
        let s = snapshot(&[
            ("", "container.d/c.conf", "[Container]\nnonsense\n"),
            ("m", "web-.pod.d/a.conf", "[Pod]\n"),
            ("m", "web.container.d/a.conf", "[Container]\n"),
        ]);
        let all = all_defaults(&s);
        let of = |one: &MachineDefault| (one.path.clone(), one.beginning.clone());
        let expected = [("container.d/c.conf", ""), ("m/web-.pod.d/a.conf", "web-")];
        let expected = expected.map(|(path, b)| (path.to_string(), b.to_string()));
        assert_eq!(all.iter().map(of).collect::<Vec<_>>(), expected);
        assert_eq!(all[0].file.problems.len(), 1);
    }

    #[test]
    fn where_a_file_can_be_new() {
        let s = some();
        let new = |path: &str| {
            let path = path_beside(path)?;
            can_be_new(&s, &path)
        };
        assert!(new("m/web.container.d/new.conf").is_ok());
        assert!(new("gone.env").is_ok());
        assert!(new("container.d/new.conf").is_ok());
        assert!(new("volume.d/c.conf").is_ok());
        for path in [
            "m/web.container.d/a.conf",
            "m/web.container.d/a b.conf",
            "m/other.container.d/a.conf",
            "container.d/c.conf",
            "container.d/a b.conf",
            "m/container.d/a.conf",
            "other.d/a.conf",
            "m/other.env",
            "m/new.container",
            "../x.env",
        ] {
            assert!(new(path).is_err(), "{path}");
        }
    }
}
