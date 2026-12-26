//! The folders quadlets are in: `/api/machines/{machine}/folders`.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use host::files::FilePath;
use host::model::Snapshot;
use quadlet::{FolderPath, QuadletFile};

use crate::App;
use crate::api::Json;
use crate::error::ApiError;
use crate::types::{Check, ErrorCode, RemoveFolder, RenameFolder};
use crate::units::{already_there, change, invalid};

fn find(snapshot: &Snapshot, folder: &str) -> Result<FolderPath, ApiError> {
    let mut there = snapshot.folder.folders.iter();
    let found = there.find(|f| f.as_str() == folder && !f.is_root());
    found.cloned().ok_or_else(|| {
        let message = format!("there is no folder called {folder}");
        ApiError::new(ErrorCode::NotFound, message)
    })
}

/// Whether `folder` can become `to`.
fn renamed(snapshot: &Snapshot, change: &RenameFolder) -> Result<[FolderPath; 2], ApiError> {
    let folder = find(snapshot, &change.folder)?;
    let to = FolderPath::new(&change.to).map_err(invalid)?;
    if to.is_root() {
        let message = "a folder needs a name".to_string();
        return Err(ApiError::new(ErrorCode::BadRequest, message));
    }
    if snapshot.folder.folders.contains(&to) {
        return Err(already_there(to.as_str()));
    }
    if is_in(&folder, to.as_str()) {
        let message = format!("{folder} can't go into itself");
        return Err(ApiError::new(ErrorCode::BadRequest, message));
    }
    Ok([folder, to])
}

fn is_in(folder: &FolderPath, path: &str) -> bool {
    let rest = path.strip_prefix(folder.as_str());
    rest.is_some_and(|rest| rest.starts_with('/'))
}

/// Every file podman reads in that folder, and where it would be.
fn files(snapshot: &Snapshot, [folder, to]: &[FolderPath; 2]) -> Vec<(FilePath, FilePath, String)> {
    let units = snapshot.units.values().map(|live| {
        let path = FilePath::of(&live.unit);
        (path, live.unit.file.to_string())
    });
    let drop_ins = snapshot.folder.drop_ins.iter();
    let drop_ins = drop_ins.map(|(path, text)| (path.clone(), text.clone()));
    let all = units.chain(drop_ins).filter_map(|(path, text)| {
        let rest = path.as_str().strip_prefix(folder.as_str())?;
        let there = rest.starts_with('/').then(|| format!("{to}{rest}"))?;
        Some((path.clone(), FilePath::parse(&there)?, text))
    });
    all.collect()
}

/// What renaming would change about the services. Nothing, usually: relative
/// paths inside the folder stay right.
pub(crate) async fn check(
    State(app): State<Arc<App>>,
    Path(machine): Path<String>,
    Json(change): Json<RenameFolder>,
) -> Result<axum::Json<Check>, ApiError> {
    let machine = app.machines.find(&machine)?;
    let snapshot = machine.snapshot();
    let both = renamed(&snapshot, &change)?;
    let changes: Vec<_> = files(&snapshot, &both)
        .into_iter()
        .flat_map(|(from, to, text)| [(from, None), (to, Some(text))])
        .collect();
    if changes.is_empty() {
        machine.files()?;
        return Ok(axum::Json(Check::default()));
    }
    let along = [(change.folder, change.to)];
    let check = machine.files()?.check_moved(&changes, &along).await?;
    // None of what is said is about one file.
    Ok(axum::Json(Check::new(&QuadletFile::default(), check)))
}

/// Everything in it goes along, also what sooth knows nothing about. What runs
/// isn't touched.
pub(crate) async fn rename(
    State(app): State<Arc<App>>,
    Path(machine): Path<String>,
    Json(change_to): Json<RenameFolder>,
) -> Result<StatusCode, ApiError> {
    let snapshot = app.machines.find(&machine)?.snapshot();
    let [folder, to] = renamed(&snapshot, &change_to)?;
    let what = format!("{folder} to {to}");
    let work = {
        let (app, machine) = (app.clone(), machine.clone());
        async move {
            let machine = app.machines.find(&machine)?;
            Ok(machine.rename_folder(&folder, &to).await?)
        }
    };
    change(&app, machine, "rename folder", what, work).await
}

/// Only an empty one goes: what else is in it may be someone's data.
pub(crate) async fn remove(
    State(app): State<Arc<App>>,
    Path(machine): Path<String>,
    Json(RemoveFolder { folder }): Json<RemoveFolder>,
) -> Result<StatusCode, ApiError> {
    let snapshot = app.machines.find(&machine)?.snapshot();
    let folder = find(&snapshot, &folder)?;
    let units = snapshot.units.values();
    let inside = units
        .filter(|live| live.unit.folder == folder || is_in(&folder, live.unit.folder.as_str()))
        .map(|live| live.unit.name.to_string());
    let inside: Vec<_> = inside.collect();
    if !inside.is_empty() {
        let message = format!("{folder} still has {}", inside.join(", "));
        return Err(ApiError::new(ErrorCode::InUse, message));
    }
    let what = folder.to_string();
    let work = {
        let (app, machine) = (app.clone(), machine.clone());
        async move {
            let machine = app.machines.find(&machine)?;
            Ok(machine.remove_folder(&folder).await?)
        }
    };
    change(&app, machine, "remove folder", what, work).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::snapshot;

    #[test]
    fn where_a_folder_can_go() {
        let s = snapshot(&[
            ("media", "web.container", "1"),
            ("media/arr", "tv.container", "2"),
            ("media", "web.container.d/a.conf", "3"),
            ("media2", "x.container", "4"),
        ]);
        let to = |to: &str| {
            let (folder, to) = ("media".to_string(), to.to_string());
            renamed(&s, &RenameFolder { folder, to })
        };
        let files = files(&s, &to("films/all").unwrap());
        let there: Vec<_> = files.iter().map(|(_, to, _)| to.as_str()).collect();
        let expected = [
            "films/all/arr/tv.container",
            "films/all/web.container",
            "films/all/web.container.d/a.conf",
        ];
        assert_eq!(there, expected);
        for bad in ["", "media", "media2", "media/new", "../x", "a.d"] {
            assert!(to(bad).is_err(), "{bad:?}");
        }
        assert!(find(&s, "").is_err() && find(&s, "tv").is_err());
    }
}
