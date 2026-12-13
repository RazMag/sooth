//! The Registries page: a thin UI over podman's registry logins (see
//! `crate::registries`). A submitted password goes straight to
//! `podman login` on stdin and is never echoed back or logged; only the
//! registry and username are.
//!
//! With machines paired, the page also shows each login's status on every
//! machine and logs in, out or makes a login permanent on the ones picked
//! (`super::registries_fleet`).

use axum::Form;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use maud::html;
use serde::{Deserialize, Serialize};
use tower_sessions::Session;

use crate::config::AppState;
use crate::error::{AppError, PageError};
use crate::registries;
use crate::web::handlers::registries_fleet::{self, Act, Report};
use crate::web::templates;
use crate::web::templates::generic::LOCAL_PLACE;
use crate::web::templates::registries::{FleetView, RegistriesPage};

/// Session key for the one-shot notice after a successful POST -- a
/// registry like `host:5000/org` doesn't sit cleanly in a redirect's query
/// string, so it travels like the Secrets page's restart report.
const FLASH_KEY: &str = "registries.flash";

#[derive(Debug, Serialize, Deserialize)]
enum Flash {
    Saved {
        registry: String,
        cleared_session: bool,
    },
    Removed {
        registry: String,
    },
    MadePermanent {
        registry: String,
    },
    /// What an action on other machines did, one line per machine.
    Fleet(Report),
}

#[derive(Deserialize)]
pub struct PrefillQuery {
    /// From a row's "Update" button: prefills the login form.
    registry: Option<String>,
    username: Option<String>,
    /// From the matrix's "Log in on…": the machines to tick, comma-separated.
    on: Option<String>,
}

pub async fn index(
    State(state): State<AppState>,
    session: Session,
    Query(q): Query<PrefillQuery>,
) -> Result<Response, PageError> {
    let registry = q
        .registry
        .as_deref()
        .filter(|r| registries::valid_registry(r))
        .unwrap_or_default();
    let username = q
        .username
        .as_deref()
        .filter(|u| !u.chars().any(char::is_control))
        .unwrap_or_default();
    let ticked: Vec<String> = match q.on.as_deref() {
        Some(on) => on
            .split(',')
            .filter(|k| !k.is_empty())
            .map(str::to_string)
            .collect(),
        None => vec![LOCAL_PLACE.to_string()],
    };
    Ok(render(
        &state,
        &session,
        (registry, username),
        &ticked,
        None,
        StatusCode::OK,
    )
    .await)
}

#[derive(Deserialize)]
pub struct LoginForm {
    csrf_token: String,
    registry: String,
    username: String,
    password: String,
    /// Set when the form offered "Log in on" choices.
    places_shown: Option<String>,
    #[serde(flatten)]
    rest: std::collections::HashMap<String, String>,
}

pub async fn login(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<LoginForm>,
) -> Result<Response, PageError> {
    if !crate::auth::csrf::verify(&session, &form.csrf_token).await {
        return Err(AppError::Csrf.into());
    }
    let registry = registries::normalize_registry(&form.registry);
    let username = form.username.trim();

    let targets =
        crate::web::handlers::raw_create::chosen_places(form.places_shown.is_some(), &form.rest);
    if targets != [LOCAL_PLACE] {
        let refuse = |msg: String| {
            let (state, session, targets) = (&state, &session, &targets);
            async move {
                render(
                    state,
                    session,
                    (registry, username),
                    targets,
                    Some(&msg),
                    StatusCode::UNPROCESSABLE_ENTITY,
                )
                .await
            }
        };
        if targets.is_empty() {
            return Ok(refuse("Pick at least one machine to log in on.".into()).await);
        }
        if let Err(e) = registries::check_login(registry, username, &form.password) {
            return Ok(refuse(e.to_string()).await);
        }
        let act = Act::Login {
            username,
            password: &form.password,
        };
        let report = registries_fleet::run_on(&state, &targets, registry, act).await;
        if report.all_failed() {
            // Nothing changed anywhere: keep the form filled in (bar the
            // password) to try again.
            return Ok(refuse(templates::registries::report_text(&report)).await);
        }
        stash(&session, Flash::Fleet(report)).await;
        return Ok(Redirect::to("/registries").into_response());
    }

    match registries::login(registry, username, &form.password).await {
        Ok(outcome) => {
            // Registry and username only -- never the password.
            tracing::info!(
                registry,
                username,
                cleared_session = outcome.cleared_session,
                "registry login saved"
            );
            stash(
                &session,
                Flash::Saved {
                    registry: registry.to_string(),
                    cleared_session: outcome.cleared_session,
                },
            )
            .await;
            Ok(Redirect::to("/registries").into_response())
        }
        Err(e) if e.is_client_error() => Ok(render(
            &state,
            &session,
            (registry, username),
            &[LOCAL_PLACE.to_string()],
            Some(&e.to_string()),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await),
        Err(e) => Err(AppError::from(e).into()),
    }
}

#[derive(Deserialize)]
pub struct LogoutForm {
    csrf_token: String,
    registry: String,
    /// The machine to log out on; this hub when absent.
    place: Option<String>,
}

/// A matrix cell's action on another machine: done there, reported on the
/// next page.
async fn act_there(
    state: &AppState,
    session: &Session,
    place: &str,
    registry: &str,
    act: Act<'_>,
) -> Response {
    let report = registries_fleet::run_on(state, &[place.to_string()], registry, act).await;
    stash(session, Flash::Fleet(report)).await;
    Redirect::to("/registries").into_response()
}

pub async fn logout(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<LogoutForm>,
) -> Result<Response, PageError> {
    if !crate::auth::csrf::verify(&session, &form.csrf_token).await {
        return Err(AppError::Csrf.into());
    }
    let registry = form.registry.trim();
    if let Some(place) = form.place.as_deref().filter(|p| *p != LOCAL_PLACE) {
        return Ok(act_there(&state, &session, place, registry, Act::Logout).await);
    }
    match registries::logout(registry).await {
        Ok(()) => {
            tracing::info!(registry, "registry login removed");
            stash(
                &session,
                Flash::Removed {
                    registry: registry.to_string(),
                },
            )
            .await;
            Ok(Redirect::to("/registries").into_response())
        }
        Err(e) if e.is_client_error() => Ok(render(
            &state,
            &session,
            ("", ""),
            &[LOCAL_PLACE.to_string()],
            Some(&e.to_string()),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await),
        Err(e) => Err(AppError::from(e).into()),
    }
}

/// `POST /registries/permanent`: a session-only login (from a plain
/// `podman login`, gone at reboot) saved as it is, so it outlasts a reboot
/// -- no password asked again.
pub async fn make_permanent(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<LogoutForm>,
) -> Result<Response, PageError> {
    if !crate::auth::csrf::verify(&session, &form.csrf_token).await {
        return Err(AppError::Csrf.into());
    }
    let registry = form.registry.trim();
    if let Some(place) = form.place.as_deref().filter(|p| *p != LOCAL_PLACE) {
        return Ok(act_there(&state, &session, place, registry, Act::MakePermanent).await);
    }
    match registries::make_permanent(registry).await {
        Ok(()) => {
            tracing::info!(registry, "session registry login saved");
            stash(
                &session,
                Flash::MadePermanent {
                    registry: registry.to_string(),
                },
            )
            .await;
            Ok(Redirect::to("/registries").into_response())
        }
        Err(e) if e.is_client_error() => Ok(render(
            &state,
            &session,
            ("", ""),
            &[LOCAL_PLACE.to_string()],
            Some(&e.to_string()),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await),
        Err(e) => Err(AppError::from(e).into()),
    }
}

async fn stash(session: &Session, flash: Flash) {
    if let Err(e) = session.insert(FLASH_KEY, flash).await {
        tracing::warn!(error = %e, "could not store registries notice in session");
    }
}

async fn render(
    state: &AppState,
    session: &Session,
    (prefill_registry, prefill_username): (&str, &str),
    ticked: &[String],
    error: Option<&str>,
    status: StatusCode,
) -> Response {
    let csrf = crate::auth::csrf::current(session)
        .await
        .unwrap_or_default();
    let (logins, list_error) = match registries::list().await {
        Ok(l) => (l, None),
        Err(e) => {
            tracing::warn!(error = %e, "listing registry logins failed");
            (
                Vec::new(),
                Some(format!("Could not list registry logins: {e}")),
            )
        }
    };
    let fleet = if state.fleet.machines().is_empty() {
        None
    } else {
        let hub = match &list_error {
            None => Ok(logins.clone()),
            Some(_) => Err("couldn't list its logins".to_string()),
        };
        let columns = registries_fleet::columns(state, hub).await;
        let rows = registries_fleet::matrix(&columns);
        Some((columns, rows, registries_fleet::choices(state)))
    };
    let saved_file = registries::auth_file()
        .map(|p| p.display().to_string())
        .unwrap_or_default();

    let notice = session
        .remove::<Flash>(FLASH_KEY)
        .await
        .ok()
        .flatten()
        .map(|flash| match flash {
            Flash::Saved {
                registry,
                cleared_session,
            } => html! {
                "Logged in to " code { (registry) } "."
                @if cleared_session {
                    " The older session-only login for it was removed, so this one is used."
                }
            },
            Flash::Removed { registry } => html! {
                "Login for " code { (registry) } " removed."
            },
            Flash::MadePermanent { registry } => html! {
                "The login for " code { (registry) } " is saved now, so it outlasts a reboot."
            },
            Flash::Fleet(report) => templates::registries::report_summary(&report),
        });

    (
        status,
        templates::registries::page(RegistriesPage {
            csrf: &csrf,
            logins: &logins,
            saved_file: &saved_file,
            prefill_registry,
            prefill_username,
            notice,
            error: error.or(list_error.as_deref()),
            fleet: fleet.as_ref().map(|(columns, rows, choices)| FleetView {
                columns,
                rows,
                choices,
                ticked,
            }),
            health: state.health.get(),
        }),
    )
        .into_response()
}
