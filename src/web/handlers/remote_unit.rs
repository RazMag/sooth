//! A unit on another machine: its page (`/machines/{id}/units/{file}`),
//! start / stop / restart there, and editing, moving and deleting its
//! quadlet. Everything goes through the machine's agent; the agent itself
//! refuses changes from a read-only hub, and this hub refuses them first
//! while the machine's sooth doesn't match its own.

use axum::Form;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use tower_sessions::Session;

use crate::config::AppState;
use crate::error::{AppError, FragmentError, PageError};
use crate::fleet::{Linked, Listing, REACH_TIMEOUT};
use crate::link::trust::Permission;
use crate::machine::Action;
use crate::quadlet::{QuadletUnit, UnitKind, naming};
use crate::systemd::UnitStatus;
use crate::web::templates::list::remote_unit_url;
use crate::web::templates::remote_unit::{
    Freshness, LOG_LINES, RemoteEditPage, RemoteUnitPage, blocked_for, live_block, menu_result,
    remote_edit_page, remote_unit_page,
};

/// Every kind, so any unit there can be found by its file name.
pub(crate) const ALL_KINDS: &[UnitKind] = &[
    UnitKind::Container,
    UnitKind::Pod,
    UnitKind::Volume,
    UnitKind::Network,
    UnitKind::Image,
    UnitKind::Build,
    UnitKind::Kube,
];

fn ago(at: u64) -> String {
    crate::web::templates::selfupdate::ago(
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(at),
    )
}

pub async fn show(
    State(state): State<AppState>,
    session: Session,
    Path((id, file_name)): Path<(String, String)>,
) -> Result<Response, PageError> {
    let linked = state
        .fleet
        .get(&id)
        .ok_or_else(|| AppError::NotFound(format!("machine '{id}'")))?;
    let listing = state.fleet.listing(&linked, ALL_KINDS).await;
    let Some((units, _)) = listing.units() else {
        let reason = match &listing {
            Listing::Unreachable { reason } => reason.as_str(),
            _ => "no answer",
        };
        return Err(
            AppError::Remote(format!("{} isn't answering: {reason}", linked.entry.name)).into(),
        );
    };
    let (unit, status) = units
        .iter()
        .find(|(u, _)| u.file_name == file_name)
        .ok_or_else(|| AppError::NotFound(format!("{file_name} on {}", linked.entry.name)))?;
    let freshness = match &listing {
        Listing::Stale { as_of, reason, .. } => Freshness::Stale {
            ago: ago(*as_of),
            reason,
        },
        _ => Freshness::Live,
    };
    let logs = if listing.is_live() {
        match tokio::time::timeout(REACH_TIMEOUT, linked.machine().logs(&file_name, LOG_LINES))
            .await
        {
            Ok(Ok(lines)) => Ok(lines),
            Ok(Err(e)) => Err(e.user_message()),
            Err(_) => Err("no answer in time".to_string()),
        }
    } else {
        Err("the machine isn't answering".to_string())
    };
    let csrf = crate::auth::csrf::current(&session)
        .await
        .unwrap_or_default();
    let known_groups = groups_of(units.iter().map(|(u, _)| u));
    Ok(remote_unit_page(RemoteUnitPage {
        machine: &linked.entry,
        unit,
        status,
        freshness,
        logs: logs.as_deref().map_err(Clone::clone),
        csrf: &csrf,
        health: state.health.get(),
        gap: state.fleet.version_gap(&id).as_deref(),
        known_groups: &known_groups,
        compare: crate::web::handlers::compare::compare_link(&state, &file_name, &id),
    })
    .into_response())
}

/// The status block on its own, as the machine has it now: what the page
/// redraws when the machine reports a change.
pub async fn live(
    State(state): State<AppState>,
    session: Session,
    Path((id, file_name)): Path<(String, String)>,
) -> Result<Response, FragmentError> {
    let linked = state
        .fleet
        .get(&id)
        .ok_or_else(|| AppError::NotFound(format!("machine '{id}'")))?;
    let cached = state
        .fleet
        .cached(&id, ALL_KINDS)
        .and_then(|(units, _)| units.into_iter().find(|(u, _)| u.file_name == file_name));
    let asked = tokio::time::timeout(REACH_TIMEOUT, linked.machine().status(&file_name)).await;
    let (status, message) = match asked {
        Ok(Ok(status)) => (status, None),
        Ok(Err(e)) => (UnitStatus::not_found(), Some(e.user_message())),
        Err(_) => (
            cached
                .as_ref()
                .map_or_else(UnitStatus::not_found, |(_, s)| s.clone()),
            Some("No answer in time.".to_string()),
        ),
    };
    let live = message.is_none();
    let gap = state.fleet.version_gap(&id);
    let blocked = match &cached {
        Some((unit, _)) => blocked_for(&linked.entry, unit, live, gap.as_deref()),
        None if live => gap,
        None => Some("The machine isn't answering.".to_string()),
    };
    let csrf = crate::auth::csrf::current(&session)
        .await
        .unwrap_or_default();
    Ok(live_block(
        &linked.entry,
        &file_name,
        &status,
        blocked.as_deref(),
        message.as_deref().map(Err),
        &csrf,
    )
    .into_response())
}

/// Every group the units are filed under, and each group above those.
fn groups_of<'a>(units: impl Iterator<Item = &'a QuadletUnit>) -> Vec<String> {
    let mut groups = std::collections::BTreeSet::new();
    for unit in units {
        let mut group = unit.group.as_str();
        while !group.is_empty() {
            groups.insert(group.to_string());
            group = group.rsplit_once('/').map_or("", |(parent, _)| parent);
        }
    }
    groups.into_iter().collect()
}

/// The machine `id`, if this hub may change its units now: Full access and
/// a sooth that matches this hub's. Whether it answers is found out by
/// asking.
pub(crate) fn writable(state: &AppState, id: &str) -> Result<Linked, AppError> {
    let linked = state
        .fleet
        .get(id)
        .ok_or_else(|| AppError::NotFound(format!("machine '{id}'")))?;
    if linked.entry.permission == Permission::ReadOnly {
        return Err(AppError::Remote(format!(
            "This hub has read-only access to {}.",
            linked.entry.name
        )));
    }
    if let Some(gap) = state.fleet.version_gap(id) {
        return Err(AppError::Remote(gap));
    }
    Ok(linked)
}

#[derive(Deserialize)]
pub struct EditForm {
    csrf_token: String,
    contents: String,
}

fn edit_page(
    state: &AppState,
    linked: &Linked,
    file_name: &str,
    raw: &str,
    csrf: &str,
    error: Option<&str>,
) -> Response {
    let status = if error.is_some() {
        StatusCode::UNPROCESSABLE_ENTITY
    } else {
        StatusCode::OK
    };
    let page = remote_edit_page(RemoteEditPage {
        machine: &linked.entry,
        file_name,
        raw,
        csrf,
        error,
        health: state.health.get(),
    });
    (status, page).into_response()
}

/// The quadlet's text as the machine has it now, in the editor.
pub async fn edit_form(
    State(state): State<AppState>,
    session: Session,
    Path((id, file_name)): Path<(String, String)>,
) -> Result<Response, PageError> {
    let linked = writable(&state, &id)?;
    let listing = state.fleet.listing(&linked, ALL_KINDS).await;
    let units = match &listing {
        Listing::Live((units, _)) => units,
        Listing::Stale { reason, .. } | Listing::Unreachable { reason } => {
            return Err(AppError::Remote(format!(
                "{} isn't answering ({reason}), so its units can't be changed from here.",
                linked.entry.name
            ))
            .into());
        }
    };
    let (unit, _) = units
        .iter()
        .find(|(u, _)| u.file_name == file_name)
        .ok_or_else(|| AppError::NotFound(format!("{file_name} on {}", linked.entry.name)))?;
    let csrf = crate::auth::csrf::current(&session)
        .await
        .unwrap_or_default();
    Ok(edit_page(
        &state, &linked, &file_name, &unit.raw, &csrf, None,
    ))
}

/// Saves the text on the machine, which checks it first; a refused file
/// comes back in the editor with the reason.
pub async fn edit_submit(
    State(state): State<AppState>,
    session: Session,
    Path((id, file_name)): Path<(String, String)>,
    Form(form): Form<EditForm>,
) -> Result<Response, PageError> {
    if !crate::auth::csrf::verify(&session, &form.csrf_token).await {
        return Err(AppError::Csrf.into());
    }
    let linked = writable(&state, &id)?;
    match linked
        .machine()
        .write_unit(&file_name, &form.contents)
        .await
    {
        Ok(()) => {
            tracing::info!(machine = %linked.entry.name, file = %file_name, "quadlet edited on another machine");
            Ok(Redirect::to(&remote_unit_url(&id, &file_name)).into_response())
        }
        Err(AppError::Quadlet(e)) if e.is_client_error() => {
            let csrf = crate::auth::csrf::current(&session)
                .await
                .unwrap_or_default();
            let error = e.to_string();
            Ok(edit_page(
                &state,
                &linked,
                &file_name,
                &form.contents,
                &csrf,
                Some(&error),
            ))
        }
        Err(e) => Err(e.into()),
    }
}

#[derive(Deserialize)]
pub struct MoveForm {
    csrf_token: String,
    #[serde(default)]
    group: String,
}

/// Files the quadlet under another group there (blank for the root), then
/// shows its page again.
pub async fn move_group(
    State(state): State<AppState>,
    session: Session,
    Path((id, file_name)): Path<(String, String)>,
    Form(form): Form<MoveForm>,
) -> Result<Response, PageError> {
    if !crate::auth::csrf::verify(&session, &form.csrf_token).await {
        return Err(AppError::Csrf.into());
    }
    let group = form.group.trim();
    if !naming::valid_group(group) {
        return Err(AppError::from(crate::quadlet::QuadletError::Validation(format!(
            "invalid group '{group}': use path segments of letters, digits, '_', '-', '.'; no '..'"
        )))
        .into());
    }
    let linked = writable(&state, &id)?;
    linked.machine().move_unit(&file_name, group).await?;
    tracing::info!(machine = %linked.entry.name, file = %file_name, group, "quadlet moved on another machine");
    Ok(Redirect::to(&remote_unit_url(&id, &file_name)).into_response())
}

/// Deletes the quadlet there, then shows that machine's services.
pub async fn delete(
    State(state): State<AppState>,
    session: Session,
    Path((id, file_name)): Path<(String, String)>,
    Form(form): Form<ActForm>,
) -> Result<Response, PageError> {
    if !crate::auth::csrf::verify(&session, &form.csrf_token).await {
        return Err(AppError::Csrf.into());
    }
    let linked = writable(&state, &id)?;
    linked.machine().delete_unit(&file_name).await?;
    tracing::info!(machine = %linked.entry.name, file = %file_name, "quadlet deleted on another machine");
    Ok(Redirect::to(&format!("/services?m={id}")).into_response())
}

#[derive(Deserialize)]
pub struct ActForm {
    csrf_token: String,
}

/// `?style=menu`: answer for a list row's menu.
#[derive(Deserialize)]
pub struct ActQuery {
    style: Option<String>,
}

fn done(action: Action) -> &'static str {
    match action {
        Action::Start => "Started.",
        Action::Stop => "Stopped.",
        Action::Restart => "Restarted.",
    }
}

/// Runs the action and answers with what happened -- always 200, so htmx
/// swaps an error in too. Every answer also tells the page to redraw the
/// Services rows (`machine-units-changed`).
pub async fn act(
    State(state): State<AppState>,
    session: Session,
    Path((id, file_name, action)): Path<(String, String, String)>,
    Query(query): Query<ActQuery>,
    Form(form): Form<ActForm>,
) -> Result<Response, PageError> {
    if !crate::auth::csrf::verify(&session, &form.csrf_token).await {
        return Err(AppError::Csrf.into());
    }
    let action = Action::parse(&action).ok_or_else(|| AppError::NotFound(action.clone()))?;
    let linked = state
        .fleet
        .get(&id)
        .ok_or_else(|| AppError::NotFound(format!("machine '{id}'")))?;
    let machine = linked.machine();
    let outcome = match state.fleet.version_gap(&id) {
        Some(gap) => Err(AppError::Remote(gap)),
        None => machine.act(&file_name, action).await,
    };
    let trigger = [("HX-Trigger", "machine-units-changed")];
    if query.style.as_deref() == Some("menu") {
        let message = outcome
            .as_ref()
            .map(|_| done(action))
            .map_err(AppError::user_message);
        let shown = match &message {
            Ok(done) => Ok(*done),
            Err(e) => Err(e.as_str()),
        };
        return Ok((trigger, menu_result(shown)).into_response());
    }
    let (status, message) = match outcome {
        Ok(status) => (status, Ok(done(action).to_string())),
        Err(e) => (
            machine
                .status(&file_name)
                .await
                .unwrap_or_else(|_| UnitStatus::not_found()),
            Err(e.user_message()),
        ),
    };
    let csrf = crate::auth::csrf::current(&session)
        .await
        .unwrap_or_default();
    let blocked = state
        .fleet
        .cached(&id, ALL_KINDS)
        .and_then(|(units, _)| units.into_iter().find(|(u, _)| u.file_name == file_name))
        .and_then(|(unit, _)| {
            blocked_for(
                &linked.entry,
                &unit,
                true,
                state.fleet.version_gap(&id).as_deref(),
            )
        });
    Ok((
        trigger,
        live_block(
            &linked.entry,
            &file_name,
            &status,
            blocked.as_deref(),
            Some(message.as_deref().map_err(String::as_str)),
            &csrf,
        ),
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::UnitRecord;

    #[test]
    fn move_offers_each_group_and_the_groups_above_it() {
        let unit = |group: &str| {
            UnitRecord {
                file_name: "web.container".into(),
                group: group.into(),
                raw: "[Container]\n".into(),
                status: None,
            }
            .into_unit(std::path::Path::new("/"))
            .unwrap()
            .0
        };
        let units = [unit(""), unit("media/tv"), unit("media"), unit("apps")];
        assert_eq!(groups_of(units.iter()), vec!["apps", "media", "media/tv"]);
    }
}
