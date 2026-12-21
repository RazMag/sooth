//! The Machines page (`/machines`) and its Add machine flow: address and
//! code (`/machines/add`, which probes the agent), then the fingerprint
//! check and a name (`/machines/pair`). Rename, rotate key, update sooth and unpair are
//! plain POSTs.

use axum::Form;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use maud::html;
use serde::{Deserialize, Serialize};
use tower_sessions::Session;

use crate::config::AppState;
use crate::error::{AppError, PageError};
use crate::fleet::AgentUpdate;
use crate::link::Fingerprint;
use crate::selfupdate::UpdateMode;
use crate::web::templates::generic::LOCAL_PLACE;
use crate::web::templates::machines::{
    ConfirmPage, HubUpdate, MachinesPage, NavMachine, Row, confirm_page, connection_status,
    machines_page, nav_machines, update_report,
};
use crate::web::templates::overview::MachineInfo;

const FLASH_KEY: &str = "machines.flash";

#[derive(Debug, Serialize, Deserialize)]
enum Flash {
    Paired {
        name: String,
        access: String,
    },
    Unpaired {
        name: String,
        confirmed: bool,
    },
    Renamed {
        name: String,
    },
    Rotated {
        name: String,
        fingerprint: String,
        other_hubs: Vec<String>,
    },
    HubRotated {
        fingerprint: String,
        waiting: Vec<String>,
    },
    Updated {
        name: String,
        from: String,
        to: Option<String>,
    },
    UpdatedAll {
        machines: Vec<(String, AgentUpdate)>,
        hub: HubUpdate,
    },
    Policy {
        name: String,
        mode: UpdateMode,
    },
}

async fn stash(session: &Session, flash: Flash) {
    if let Err(e) = session.insert(FLASH_KEY, flash).await {
        tracing::warn!(error = %e, "could not store the machines notice in session");
    }
}

async fn csrf(session: &Session) -> String {
    crate::auth::csrf::current(session)
        .await
        .unwrap_or_default()
}

async fn check_csrf(session: &Session, token: &str) -> Result<(), PageError> {
    if crate::auth::csrf::verify(session, token).await {
        Ok(())
    } else {
        Err(AppError::Csrf.into())
    }
}

async fn reach_all(state: &AppState) -> Vec<Row> {
    state
        .fleet
        .check_all()
        .await
        .into_iter()
        .map(|(m, reach)| Row {
            via: m.via(),
            last_answered: state
                .fleet
                .seen(&m.entry.id)
                .and_then(|s| s.online_at)
                .map(|at| {
                    crate::web::templates::selfupdate::ago(
                        std::time::UNIX_EPOCH + std::time::Duration::from_secs(at),
                    )
                }),
            gap: state.fleet.version_gap(&m.entry.id),
            entry: m.entry,
            reach,
        })
        .collect()
}

async fn render_list(
    state: &AppState,
    session: &Session,
    address: &str,
    error: Option<&str>,
    status: StatusCode,
) -> Response {
    let csrf = csrf(session).await;
    let rows = reach_all(state).await;
    let notice = session
        .remove::<Flash>(FLASH_KEY)
        .await
        .ok()
        .flatten()
        .map(|flash| match flash {
            Flash::Paired { name, access } => html! {
                "Paired with " strong { (name) } " (" (access) " access)."
            },
            Flash::Unpaired { name, confirmed } => html! {
                "Unpaired " strong { (name) } "."
                @if !confirmed {
                    " It didn't answer, so it may still list this hub until you run "
                    code { "sooth --pair-code" } " there and pair again, or remove "
                    code { "link/hubs.toml" } " on it."
                }
            },
            Flash::Renamed { name } => html! { "Renamed to " strong { (name) } "." },
            Flash::Rotated {
                name,
                fingerprint,
                other_hubs,
            } => html! {
                strong { (name) } " has a new key: " code.fingerprint { (fingerprint) } "."
                @if !other_hubs.is_empty() {
                    " It was also paired with " (other_hubs.join(", "))
                    ", which " (if other_hubs.len() == 1 { "has" } else { "have" })
                    " to pair with it again."
                }
            },
            Flash::Updated { name, from, to } => html! {
                @match to {
                    Some(to) => {
                        strong { (name) } " installed sooth " (to) " (from " (from)
                        ") and is restarting into it. It's back in a few seconds; its "
                        "services keep running meanwhile."
                    }
                    None => { strong { (name) } " already runs the latest sooth (" (from) ")." }
                }
            },
            Flash::UpdatedAll { machines, hub } => update_report(&machines, &hub),
            Flash::Policy { name, mode } => html! {
                strong { (name) } " now " (crate::web::templates::machines::policy_phrase(mode)) "."
            },
            Flash::HubRotated {
                fingerprint,
                waiting,
            } => html! {
                "This hub has a new key: " code.fingerprint { (fingerprint) } "."
                @if waiting.is_empty() {
                    " Every machine has been told."
                } @else {
                    " " (waiting.join(", ")) " didn't answer and "
                    (if waiting.len() == 1 { "is" } else { "are" })
                    " called with the old key until told, when "
                    (if waiting.len() == 1 { "it next answers" } else { "they next answer" }) "."
                }
            },
        });
    let hub_name = MachineInfo::detect().hostname;
    (
        status,
        machines_page(MachinesPage {
            csrf: &csrf,
            hub_name: &hub_name,
            hub_fingerprint: state.fleet.fingerprint().to_string(),
            rows: &rows,
            address,
            notice,
            error,
            ssh_key: state.fleet.ssh_setup().map(|s| s.key.public).ok(),
            health: state.health.get(),
            hub_policy: state.self_update.policy(),
        }),
    )
        .into_response()
}

/// The sidebar's other machines, each with a dot for how it last answered
/// (`fleet::monitor` keeps that current). Loaded by every page's sidebar and
/// redrawn on `machines-changed`.
pub async fn nav(State(state): State<AppState>) -> maud::Markup {
    let items: Vec<NavMachine> = state
        .fleet
        .machines()
        .into_iter()
        .map(|m| NavMachine {
            online: state.fleet.seen(&m.entry.id).map(|s| s.reach.is_online()),
            id: m.entry.id,
            name: m.entry.name,
        })
        .collect();
    nav_machines(&items)
}

/// The sidebar's line about machines that didn't answer their last check,
/// redrawn on `machines-changed`.
pub async fn status(State(state): State<AppState>) -> maud::Markup {
    let silent: Vec<String> = state
        .fleet
        .machines()
        .into_iter()
        .filter(|m| {
            state
                .fleet
                .seen(&m.entry.id)
                .is_some_and(|s| !s.reach.is_online())
        })
        .map(|m| m.entry.name)
        .collect();
    connection_status(&silent)
}

pub async fn index(State(state): State<AppState>, session: Session) -> Response {
    render_list(&state, &session, "", None, StatusCode::OK).await
}

#[derive(Deserialize)]
pub struct AddForm {
    csrf_token: String,
    address: String,
    code: String,
    /// The agent's port behind an SSH address; blank for the default.
    #[serde(default)]
    agent_port: String,
}

/// The agent port field: blank is the default, anything else a port.
fn agent_port(field: &str) -> Result<Option<u16>, AppError> {
    let field = field.trim();
    if field.is_empty() {
        return Ok(None);
    }
    field
        .parse::<u16>()
        .ok()
        .filter(|p| *p > 0)
        .map(Some)
        .ok_or_else(|| {
            crate::quadlet::QuadletError::Validation(format!("'{field}' isn't a port")).into()
        })
}

/// Step one: reach the agent without trusting it yet, and show its key.
pub async fn add(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<AddForm>,
) -> Result<Response, PageError> {
    check_csrf(&session, &form.csrf_token).await?;
    let address = form.address.trim();
    let probed = match agent_port(&form.agent_port) {
        Ok(port) => state.fleet.probe(address, port).await.map(|p| (p, port)),
        Err(e) => Err(e),
    };
    match probed {
        Ok(((fingerprint, hello), port)) => {
            let csrf = csrf(&session).await;
            Ok(confirm_page(ConfirmPage {
                csrf: &csrf,
                address,
                agent_port: port,
                code: form.code.trim(),
                fingerprint: fingerprint.to_string(),
                hello: &hello,
                name: &hello.hostname,
                error: None,
                health: state.health.get(),
            })
            .into_response())
        }
        Err(e) => Ok(render_list(
            &state,
            &session,
            address,
            Some(&e.user_message()),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await),
    }
}

#[derive(Deserialize)]
pub struct PairForm {
    csrf_token: String,
    address: String,
    code: String,
    fingerprint: String,
    name: String,
    #[serde(default)]
    agent_port: String,
}

/// Step two: pair over a connection pinned to the key the person confirmed.
pub async fn pair(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<PairForm>,
) -> Result<Response, PageError> {
    check_csrf(&session, &form.csrf_token).await?;
    let fingerprint = Fingerprint::parse(&form.fingerprint)
        .ok_or_else(|| AppError::NotFound("fingerprint".into()))?;
    let added = match agent_port(&form.agent_port) {
        Ok(port) => {
            state
                .fleet
                .add(&form.address, port, fingerprint, &form.code, &form.name)
                .await
        }
        Err(e) => Err(e),
    };
    match added {
        Ok(entry) => {
            stash(
                &session,
                Flash::Paired {
                    name: entry.name,
                    access: entry.permission.label().to_string(),
                },
            )
            .await;
            Ok(Redirect::to("/machines").into_response())
        }
        // Back to step one: a wrong or expired code needs a new one typed in.
        Err(e) => Ok(render_list(
            &state,
            &session,
            &form.address,
            Some(&e.user_message()),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await),
    }
}

#[derive(Deserialize)]
pub struct RenameForm {
    csrf_token: String,
    id: String,
    name: String,
}

pub async fn rename(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<RenameForm>,
) -> Result<Response, PageError> {
    check_csrf(&session, &form.csrf_token).await?;
    match state.fleet.rename(&form.id, &form.name) {
        Ok(()) => {
            stash(
                &session,
                Flash::Renamed {
                    name: form.name.trim().to_string(),
                },
            )
            .await;
            Ok(Redirect::to("/machines").into_response())
        }
        Err(e) if e.status() == StatusCode::UNPROCESSABLE_ENTITY => Ok(render_list(
            &state,
            &session,
            "",
            Some(&e.user_message()),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await),
        Err(e) => Err(e.into()),
    }
}

#[derive(Deserialize)]
pub struct RemoveForm {
    csrf_token: String,
    id: String,
}

pub async fn remove(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<RemoveForm>,
) -> Result<Response, PageError> {
    check_csrf(&session, &form.csrf_token).await?;
    let name = state
        .fleet
        .get(&form.id)
        .map(|m| m.entry.name)
        .unwrap_or_else(|| form.id.clone());
    let confirmed = state.fleet.remove(&form.id).await?;
    stash(&session, Flash::Unpaired { name, confirmed }).await;
    Ok(Redirect::to("/machines").into_response())
}

#[derive(Deserialize)]
pub struct RotateForm {
    csrf_token: String,
    id: String,
}

/// Gives a machine a new key (see `Fleet::rotate_key`). A failure is shown
/// on the page; the old key keeps working unless the hub had already saved
/// the new one, in which case the next check finishes the switch.
pub async fn rotate(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<RotateForm>,
) -> Result<Response, PageError> {
    check_csrf(&session, &form.csrf_token).await?;
    let name = state
        .fleet
        .get(&form.id)
        .map(|m| m.entry.name)
        .ok_or_else(|| AppError::NotFound(form.id.clone()))?;
    match state.fleet.rotate_key(&form.id).await {
        Ok((fingerprint, other_hubs)) => {
            stash(
                &session,
                Flash::Rotated {
                    name,
                    fingerprint: fingerprint.to_string(),
                    other_hubs,
                },
            )
            .await;
            Ok(Redirect::to("/machines").into_response())
        }
        Err(e) => {
            let message = format!("Couldn't change {name}'s key: {}", e.user_message());
            let status = if e.status() == StatusCode::UNPROCESSABLE_ENTITY {
                StatusCode::UNPROCESSABLE_ENTITY
            } else {
                StatusCode::BAD_GATEWAY
            };
            Ok(render_list(&state, &session, "", Some(&message), status).await)
        }
    }
}

/// Has a machine install the latest sooth and restart (see
/// `Fleet::update_sooth`). A failure is shown on the page.
pub async fn update(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<RotateForm>,
) -> Result<Response, PageError> {
    check_csrf(&session, &form.csrf_token).await?;
    let name = state
        .fleet
        .get(&form.id)
        .map(|m| m.entry.name)
        .ok_or_else(|| AppError::NotFound(form.id.clone()))?;
    match state.fleet.update_sooth(&form.id).await {
        Ok(done) => {
            stash(
                &session,
                Flash::Updated {
                    name,
                    from: done.from,
                    to: done.to,
                },
            )
            .await;
            Ok(Redirect::to("/machines").into_response())
        }
        Err(e) => {
            let message = format!("Couldn't update sooth on {name}: {}", e.user_message());
            let status = if e.status() == StatusCode::UNPROCESSABLE_ENTITY {
                StatusCode::UNPROCESSABLE_ENTITY
            } else {
                StatusCode::BAD_GATEWAY
            };
            Ok(render_list(&state, &session, "", Some(&message), status).await)
        }
    }
}

#[derive(Deserialize)]
pub struct PolicyForm {
    csrf_token: String,
    /// A machine's id, or `local` for this hub.
    id: String,
    mode: String,
}

/// Sets how a machine (or this hub) updates sooth: Off, Notify or Auto.
pub async fn update_policy(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<PolicyForm>,
) -> Result<Response, PageError> {
    check_csrf(&session, &form.csrf_token).await?;
    let Some(mode) = UpdateMode::parse(&form.mode) else {
        return Ok(render_list(
            &state,
            &session,
            "",
            Some("Pick Off, Notify or Auto."),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await);
    };
    let (name, result) = if form.id == LOCAL_PLACE {
        let name = format!("{} (this hub)", MachineInfo::detect().hostname);
        let result = state
            .self_update
            .set_mode(mode)
            .map(|_| ())
            .map_err(|e| e.to_string());
        (name, result)
    } else {
        let name = state
            .fleet
            .get(&form.id)
            .map(|m| m.entry.name)
            .ok_or_else(|| AppError::NotFound(form.id.clone()))?;
        let result = state
            .fleet
            .set_update_mode(&form.id, mode)
            .await
            .map(|_| ())
            .map_err(|e| e.user_message());
        (name, result)
    };
    match result {
        Ok(()) => {
            stash(&session, Flash::Policy { name, mode }).await;
            Ok(Redirect::to("/machines").into_response())
        }
        Err(e) => {
            let message = format!("Couldn't change how {name} updates: {e}");
            Ok(render_list(
                &state,
                &session,
                "",
                Some(&message),
                StatusCode::BAD_GATEWAY,
            )
            .await)
        }
    }
}

/// Only one Update everything at a time.
static UPDATING_ALL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// How long after answering the hub restarts into its new sooth, so the
/// page reaches the browser first.
const HUB_RESTART_AFTER: std::time::Duration = std::time::Duration::from_millis(500);

/// The machines that failed to update: while any did, the hub stays on its
/// version, since a hub newer than an agent may no longer manage it.
fn holding_back(machines: &[(String, AgentUpdate)]) -> Vec<String> {
    machines
        .iter()
        .filter(|(_, u)| matches!(u, AgentUpdate::Failed(_)))
        .map(|(name, _)| name.clone())
        .collect()
}

/// Update everything: every machine this hub may change updates sooth
/// first (`Fleet::update_all`), then this hub, unless one of them failed.
/// When the hub installs a new version it answers with a restarting page
/// carrying the report, since restarting ends every sign-in.
pub async fn update_all(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<RotateHubForm>,
) -> Result<Response, PageError> {
    check_csrf(&session, &form.csrf_token).await?;
    let Ok(_held) = UPDATING_ALL.try_lock() else {
        return Ok(render_list(
            &state,
            &session,
            "",
            Some("Update everything is already running."),
            StatusCode::CONFLICT,
        )
        .await);
    };
    let machines: Vec<(String, AgentUpdate)> = state
        .fleet
        .update_all()
        .await
        .into_iter()
        .map(|(entry, outcome)| (entry.name, outcome))
        .collect();
    let held = holding_back(&machines);
    let hub = if !held.is_empty() {
        HubUpdate::Held(held)
    } else {
        let repo = state.self_update.config_snapshot().repo;
        match crate::selfupdate::update_once(&repo, None, None).await {
            Ok(Some(to)) => HubUpdate::Restarting { to },
            Ok(None) => HubUpdate::Current,
            Err(e) => HubUpdate::Failed(e.to_string()),
        }
    };
    tracing::info!(machines = machines.len(), hub = ?hub, "update everything finished");
    if matches!(hub, HubUpdate::Restarting { .. }) {
        let restart = state.restart.clone();
        tokio::spawn(async move {
            tokio::time::sleep(HUB_RESTART_AFTER).await;
            restart.notify_one();
        });
        return Ok(crate::web::templates::settings::restarting_page_with(
            "/machines",
            update_report(&machines, &hub),
        )
        .into_response());
    }
    stash(&session, Flash::UpdatedAll { machines, hub }).await;
    Ok(Redirect::to("/machines").into_response())
}

#[derive(Deserialize)]
pub struct RotateHubForm {
    csrf_token: String,
}

/// Gives this hub a new key and tells every machine (see
/// `Fleet::rotate_hub_key`).
pub async fn rotate_hub(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<RotateHubForm>,
) -> Result<Response, PageError> {
    check_csrf(&session, &form.csrf_token).await?;
    match state.fleet.rotate_hub_key().await {
        Ok((fingerprint, waiting)) => {
            stash(
                &session,
                Flash::HubRotated {
                    fingerprint: fingerprint.to_string(),
                    waiting,
                },
            )
            .await;
            Ok(Redirect::to("/machines").into_response())
        }
        Err(e) => {
            let message = format!("Couldn't change this hub's key: {}", e.user_message());
            Ok(render_list(&state, &session, "", Some(&message), e.status()).await)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_that_failed_to_update_holds_the_hub_back() {
        let ok = (
            "Pi".to_string(),
            AgentUpdate::Current {
                version: "2.0.0".into(),
            },
        );
        let off = ("Box".to_string(), AgentUpdate::Skipped("offline".into()));
        assert!(holding_back(&[ok.clone(), off.clone()]).is_empty());
        let bad = ("Nas".to_string(), AgentUpdate::Failed("503".into()));
        assert_eq!(holding_back(&[ok, bad, off]), vec!["Nas".to_string()]);
    }
}
