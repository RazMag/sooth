//! The host environment the systemd user manager hands to the quadlet
//! generator -- the variables a quadlet file can reference as `${NAME}`.
//!
//! sooth manages its own slice of this through an `environment.d` drop-in
//! (see `crate::hostenv`); every change is also pushed to the running
//! manager over D-Bus so it applies without a re-login. Variables configured
//! in other files are shown read-only.
//!
//! With machines paired, the page also compares each variable across them
//! and sets or removes one on the machines picked
//! (`super::hostenv_fleet`).

use axum::Form;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use tower_sessions::Session;

use crate::config::AppState;
use crate::error::{AppError, PageError};
use crate::hostenv;
use crate::web::handlers::hostenv_fleet::{self, Act, Report};
use crate::web::templates;
use crate::web::templates::environment::{EnvironmentPage, FleetView};
use crate::web::templates::generic::LOCAL_PLACE;

/// Session key for what a change on other machines did, shown once on the
/// next page.
const FLEET_FLASH_KEY: &str = "environment.fleet_report";

#[derive(Deserialize)]
pub struct FlashQuery {
    /// `?set=1` / `?unset=1` after a successful redirect; `&live=0` when the
    /// file was written but the D-Bus push to the running manager failed.
    set: Option<u8>,
    unset: Option<u8>,
    live: Option<u8>,
    /// `?name=FOO` from a "missing host variable" link: prefills the add
    /// form's name (ignored unless it's a valid variable name).
    name: Option<String>,
    /// From the matrix's "Set on…": the value to prefill, and the machines
    /// to tick, comma-separated.
    value: Option<String>,
    on: Option<String>,
}

pub async fn index(
    State(state): State<AppState>,
    session: Session,
    Query(flash): Query<FlashQuery>,
) -> Result<Response, PageError> {
    let notice = match (flash.set.is_some(), flash.unset.is_some(), flash.live) {
        (true, _, Some(0)) => Some(
            "Saved to the environment.d drop-in. It could not be applied to the running \
             manager — it will take effect on your next login.",
        ),
        (_, true, Some(0)) => Some(
            "Removed from the environment.d drop-in. The running manager still has it — \
             it clears on your next login.",
        ),
        (true, _, _) => Some("Variable set."),
        (_, true, _) => Some("Variable removed."),
        _ => None,
    };
    let prefill = flash
        .name
        .as_deref()
        .filter(|n| hostenv::valid_name(n))
        .map(|n| {
            let value = flash
                .value
                .as_deref()
                .filter(|v| hostenv::valid_value(v))
                .unwrap_or_default();
            (n, value)
        });
    let ticked: Vec<String> = match flash.on.as_deref() {
        Some(on) => on
            .split(',')
            .filter(|k| !k.is_empty())
            .map(str::to_string)
            .collect(),
        None => vec![LOCAL_PLACE.to_string()],
    };
    Ok(render(&state, &session, prefill, &ticked, notice, None).await)
}

#[derive(Deserialize)]
pub struct AddForm {
    csrf_token: String,
    name: String,
    value: String,
    /// Set when the form offered "Set on" choices.
    places_shown: Option<String>,
    #[serde(flatten)]
    rest: std::collections::HashMap<String, String>,
}

pub async fn add(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<AddForm>,
) -> Result<Response, PageError> {
    if !crate::auth::csrf::verify(&session, &form.csrf_token).await {
        return Err(AppError::Csrf.into());
    }

    let name = form.name.trim();
    let value = form.value.as_str();
    let prefill = (name, value);

    let targets =
        crate::web::handlers::raw_create::chosen_places(form.places_shown.is_some(), &form.rest);
    let refuse = |msg: String| {
        let (state, session, targets) = (&state, &session, &targets);
        async move {
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                render(state, session, Some(prefill), targets, None, Some(&msg)).await,
            )
                .into_response()
        }
    };
    if targets.is_empty() {
        return Ok(refuse("Pick at least one machine to set it on.".into()).await);
    }
    if let Some(why) = hostenv::check(name, value) {
        return Ok(refuse(why.to_string()).await);
    }
    if targets != [LOCAL_PLACE] {
        let report = hostenv_fleet::run_on(&state, &targets, name, Act::Set(value)).await;
        if report.all_failed() {
            return Ok(refuse(templates::environment::report_text(&report)).await);
        }
        stash(&session, &report).await;
        return Ok(Redirect::to("/environment").into_response());
    }

    let live_ok = state.machine.set_host_var(name, value).await?;
    Ok(Redirect::to(redirect_target("set", live_ok)).into_response())
}

#[derive(Deserialize)]
pub struct RemoveForm {
    csrf_token: String,
    name: String,
    /// The machine to remove it on; this hub when absent.
    place: Option<String>,
}

async fn stash(session: &Session, report: &Report) {
    if let Err(e) = session.insert(FLEET_FLASH_KEY, report).await {
        tracing::warn!(error = %e, "could not store the host variable report in session");
    }
}

pub async fn remove(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<RemoveForm>,
) -> Result<Response, PageError> {
    if !crate::auth::csrf::verify(&session, &form.csrf_token).await {
        return Err(AppError::Csrf.into());
    }
    let name = form.name.trim();

    if let Some(place) = form.place.as_deref().filter(|p| *p != LOCAL_PLACE) {
        let report = hostenv_fleet::run_on(&state, &[place.to_string()], name, Act::Unset).await;
        stash(&session, &report).await;
        return Ok(Redirect::to("/environment").into_response());
    }
    let live_ok = match state.machine.unset_host_var(name).await {
        Ok(live) => live,
        Err(AppError::Quadlet(crate::quadlet::QuadletError::Validation(msg))) => {
            let ticked = [LOCAL_PLACE.to_string()];
            return Ok((
                StatusCode::UNPROCESSABLE_ENTITY,
                render(&state, &session, None, &ticked, None, Some(&msg)).await,
            )
                .into_response());
        }
        Err(e) => return Err(e.into()),
    };

    Ok(Redirect::to(redirect_target("unset", live_ok)).into_response())
}

fn redirect_target(action: &str, live_ok: bool) -> &'static str {
    match (action, live_ok) {
        ("set", true) => "/environment?set=1",
        ("set", false) => "/environment?set=1&live=0",
        ("unset", true) => "/environment?unset=1",
        _ => "/environment?unset=1&live=0",
    }
}

async fn render(
    state: &AppState,
    session: &Session,
    prefill: Option<(&str, &str)>,
    ticked: &[String],
    notice: Option<&str>,
    error: Option<&str>,
) -> Response {
    let csrf = crate::auth::csrf::current(session)
        .await
        .unwrap_or_default();
    let configured = hostenv::load().unwrap_or_default();
    let live = state.systemd.environment().await.unwrap_or_default();
    let fleet = if state.fleet.machines().is_empty() {
        None
    } else {
        let columns = hostenv_fleet::columns(state).await;
        let rows = hostenv_fleet::matrix(&columns);
        Some((
            columns,
            rows,
            crate::web::handlers::fleet_pick::choices(state),
        ))
    };
    let report = session
        .remove::<Report>(FLEET_FLASH_KEY)
        .await
        .ok()
        .flatten()
        .map(|r| templates::environment::report_summary(&r));
    let managed_file = hostenv::managed_file()
        .map(|p| p.display().to_string())
        .unwrap_or_default();

    templates::environment::page(EnvironmentPage {
        csrf: &csrf,
        configured: &configured,
        live: &live,
        managed_file: &managed_file,
        prefill,
        notice,
        report,
        error,
        fleet: fleet.as_ref().map(|(columns, rows, choices)| FleetView {
            columns,
            rows,
            choices,
            ticked,
        }),
        health: state.health.get(),
    })
    .into_response()
}
