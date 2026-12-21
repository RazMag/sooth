//! The machine API an agent (`sooth --agent`) serves and
//! [`super::remote::RemoteMachine`] calls. JSON only, no UI, served over
//! mutual TLS (`link::listener`): every caller shows a client certificate,
//! and every route but the two pairing ones needs that certificate to be a
//! hub this agent pinned (`link::trust::HubStore`).
//!
//! | Route | Who | Answer |
//! |---|---|---|
//! | `GET /api/v1/hello` | anyone | [`Hello`] |
//! | `POST /api/v1/pair` | anyone with the code | [`Paired`], and the caller is pinned |
//! | `DELETE /api/v1/pair` | a paired hub | the hub is forgotten |
//! | `POST /api/v1/pair/key` | a paired hub | [`KeyChoice`] in: the hub's next key, trusted from now on and pinned once it calls with it |
//! | `GET /api/v1/info` | a paired hub | [`Facts`](super::Facts) |
//! | `GET /api/v1/units?kinds=container,pod` | a paired hub | `[UnitRecord]` (status only for `kinds`) |
//! | `GET /api/v1/units/{file}/status` | a paired hub | `UnitStatus` |
//! | `POST /api/v1/units/{file}/{start,stop,restart}` | a hub with Full access | `UnitStatus` afterwards |
//! | `POST /api/v1/units` | a hub with Full access | [`NewUnit`] in: a new quadlet (refused with 422 if its name is taken or the file is bad) |
//! | `PUT /api/v1/units/{file}` | a hub with Full access | [`UnitContents`] in: the quadlet's new text (checked first, 422 if bad) |
//! | `POST /api/v1/units/{file}/move` | a hub with Full access | [`GroupChoice`] in: the group to file it under |
//! | `DELETE /api/v1/units/{file}` | a hub with Full access | the quadlet is deleted |
//! | `GET /api/v1/secrets` | a paired hub | `[SecretInfo]`: the podman secrets there, names and dates only |
//! | `PUT /api/v1/secrets/{name}` | a hub with Full access | [`SecretValue`] in: creates or replaces it, then restarts its users if asked; [`SecretRestarts`] out |
//! | `GET /api/v1/registries` | a paired hub | `[RegistryLogin]`: the registry logins there, names and users only |
//! | `POST /api/v1/registries` | a hub with Full access | [`RegistryCredentials`] in: `podman login` there; [`LoginOutcome`](crate::registries::LoginOutcome) out |
//! | `POST /api/v1/registries/logout` | a hub with Full access | [`RegistryChoice`] in: logs out of it everywhere it's stored |
//! | `POST /api/v1/registries/permanent` | a hub with Full access | [`RegistryChoice`] in: its session-only login is saved so it outlasts a reboot |
//! | `GET /api/v1/hostenv` | a paired hub | `[HostVar]`: the `${NAME}`s configured there or used by a unit there, nothing else of its environment |
//! | `PUT /api/v1/hostenv/{name}` | a hub with Full access | [`HostVarValue`] in: set in sooth's drop-in and the running manager; [`HostVarApplied`] out |
//! | `DELETE /api/v1/hostenv/{name}` | a hub with Full access | removed from sooth's drop-in and the running manager; [`HostVarApplied`] out |
//! | `GET /api/v1/units/{file}/env` | a hub with Full access | [`UnitEnv`]: a Container's or Build's environment variables, for a copy elsewhere |
//! | `GET /api/v1/units/{file}/logs?lines=N` | a paired hub | `[LogLine]` (default 200, at most [`MAX_LOG_LINES`]) |
//! | `GET /api/v1/events` | a paired hub | Server-Sent Events, each a JSON [`MachineChange`] (a unit's new status, or the set of quadlets changed), with a keep-alive comment every 15 s |
//! | `POST /api/v1/update` | a hub with Full access | [`UpdateDone`]: installs the latest sooth release if it's newer, then restarts into it |
//! | `POST /api/v1/key` | a hub with Full access | [`NextKey`]: the key a commit would switch to |
//! | `POST /api/v1/key/commit` | a hub with Full access | [`KeyChoice`] in; the agent serves that key from now on |
//!
//! The two key routes rotate this agent's key (see `link::rotate`).
//!
//! A failure answers with its HTTP status and `{"error": "..."}`.

use std::sync::Arc;

use axum::extract::{ConnectInfo, Path, Query, Request, State};
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use futures_util::Stream;
use serde::{Deserialize, Serialize};
use tower_http::trace::{DefaultOnResponse, TraceLayer};

use super::{Action, Facts, MAX_LOG_LINES, Machine};
use crate::error::AppError;
use crate::events::{EventSender, MachineChange};
use crate::link::listener::Peer;
use crate::link::rotate::{AgentKey, CommitRefused};
use crate::link::trust::{HubStore, Permission, TrustedHub};
use crate::link::{API_VERSION, Fingerprint};
use crate::quadlet::{QuadletError, UnitKind};
use crate::selfupdate::{UpdateMode, UpdatePolicy};

/// The version prefix every route lives under.
pub const PREFIX: &str = "/api/v1";

#[derive(Clone)]
pub struct ApiState {
    pub machine: Machine,
    pub hubs: Arc<HubStore>,
    pub key: Arc<AgentKey>,
    /// This machine's own changes, fed by the same systemd and quadlet
    /// watches a hub runs; `/events` relays them.
    pub events: EventSender,
    /// Flips to `true` on shutdown, ending open `/events` streams so the
    /// server's graceful shutdown doesn't wait on them forever.
    pub shutdown: tokio::sync::watch::Receiver<bool>,
    pub updater: Updater,
}

/// How this agent updates sooth when a hub asks (`POST /update`), and the
/// self-update setting a hub reads (`GET /info`) and changes (`PUT /update`).
#[derive(Clone)]
pub enum Updater {
    /// The latest GitHub release of the agent's `[self_update]` repo over
    /// the running binary, then `restart` to re-execute into it. `manager`
    /// is the agent's own self-update loop, whose mode a hub may change.
    /// `busy` keeps two hubs from downloading at once.
    Releases {
        manager: crate::selfupdate::SelfUpdateManager,
        restart: Arc<tokio::sync::Notify>,
        busy: Arc<tokio::sync::Mutex<()>>,
    },
    /// Tests: answers `to` without touching anything, counting the calls,
    /// and keeps `mode` in memory.
    #[cfg(test)]
    Fake {
        to: Option<String>,
        asked: Arc<std::sync::atomic::AtomicUsize>,
        mode: Arc<std::sync::Mutex<UpdateMode>>,
    },
}

impl Updater {
    pub fn releases(
        manager: crate::selfupdate::SelfUpdateManager,
        restart: Arc<tokio::sync::Notify>,
    ) -> Self {
        Self::Releases {
            manager,
            restart,
            busy: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    pub fn policy(&self) -> UpdatePolicy {
        match self {
            Self::Releases { manager, .. } => manager.policy(),
            #[cfg(test)]
            Self::Fake { mode, .. } => UpdatePolicy {
                mode: *mode.lock().unwrap(),
                available: None,
            },
        }
    }

    fn set_mode(&self, to: UpdateMode) -> Result<UpdatePolicy, ApiError> {
        match self {
            Self::Releases { manager, .. } => manager.set_mode(to).map_err(|e| {
                tracing::warn!(error = %e, "couldn't change the self-update mode");
                ApiError(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("couldn't save the update setting: {e}"),
                )
            }),
            #[cfg(test)]
            Self::Fake { mode, .. } => {
                *mode.lock().unwrap() = to;
                Ok(self.policy())
            }
        }
    }
}

/// How long after answering an update the agent restarts, so the answer
/// reaches the hub first.
const RESTART_AFTER: std::time::Duration = std::time::Duration::from_millis(500);

/// How often an idle `/events` stream sends a keep-alive comment.
pub const EVENTS_KEEP_ALIVE: std::time::Duration = std::time::Duration::from_secs(15);

pub fn router(state: ApiState) -> Router {
    let actions = [Action::Start, Action::Stop, Action::Restart];
    let mut paired = Router::new()
        .route("/pair", axum::routing::delete(unpair))
        .route("/pair/key", post(announce_hub_key))
        .route("/info", get(info))
        .route("/events", get(events))
        .route("/units", get(units).post(create_unit))
        .route(
            "/units/{file}",
            axum::routing::put(write_unit).delete(delete_unit),
        )
        .route("/units/{file}/move", post(move_unit))
        .route("/units/{file}/env", get(unit_env))
        .route("/secrets", get(list_secrets))
        .route("/secrets/{name}", axum::routing::put(set_secret))
        .route("/hostenv", get(list_host_vars))
        .route(
            "/hostenv/{name}",
            axum::routing::put(set_host_var).delete(unset_host_var),
        )
        .route("/registries", get(list_registries).post(registry_login))
        .route("/registries/logout", post(registry_logout))
        .route("/registries/permanent", post(registry_make_permanent))
        .route("/units/{file}/status", get(status))
        .route("/units/{file}/logs", get(logs))
        .route("/update", post(update).put(set_update_mode))
        .route("/key", post(next_key))
        .route("/key/commit", post(commit_key));
    for action in actions {
        paired = paired.route(
            &format!("/units/{{file}}/{}", action.as_str()),
            post(
                move |s: State<ApiState>, h: Extension<TrustedHub>, f: Path<String>| {
                    act(s, h, f, action)
                },
            ),
        );
    }
    let api = Router::new()
        .route("/hello", get(hello))
        .route("/pair", post(pair))
        .merge(paired.layer(middleware::from_fn_with_state(state.clone(), require_hub)));
    Router::new()
        .nest(PREFIX, api)
        .layer(
            TraceLayer::new_for_http()
                .on_response(DefaultOnResponse::new().level(tracing::Level::INFO)),
        )
        .with_state(state)
}

/// The body of every failed answer.
#[derive(Debug, Serialize, Deserialize)]
pub struct ApiErrorBody {
    pub error: String,
}

struct ApiError(StatusCode, String);

impl<E: Into<AppError>> From<E> for ApiError {
    fn from(e: E) -> Self {
        let e = e.into();
        let status = e.status();
        if status.is_server_error() {
            tracing::error!(error = %e, "agent API request failed");
        }
        // A bad quadlet travels as the bare reason: the hub shows it under
        // its own heading.
        let message = match e {
            AppError::Quadlet(QuadletError::Validation(m) | QuadletError::GeneratorRejected(m)) => {
                m
            }
            e => e.user_message(),
        };
        Self(status, message)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(ApiErrorBody { error: self.1 })).into_response()
    }
}

fn refuse(status: StatusCode, message: impl Into<String>) -> Response {
    ApiError(status, message.into()).into_response()
}

/// The caller's certificate fingerprint. Always present behind the TLS
/// listener; a router served some other way has no callers it can trust.
fn caller(peer: &Peer) -> Result<Fingerprint, ApiError> {
    peer.fingerprint.ok_or_else(|| {
        ApiError(
            StatusCode::UNAUTHORIZED,
            "a client certificate is required".into(),
        )
    })
}

async fn require_hub(
    State(state): State<ApiState>,
    ConnectInfo(peer): ConnectInfo<Peer>,
    mut req: Request,
    next: Next,
) -> Response {
    match peer.fingerprint.and_then(|fp| state.hubs.find(&fp)) {
        Some(hub) => {
            req.extensions_mut().insert(hub);
            next.run(req).await
        }
        None => refuse(
            StatusCode::UNAUTHORIZED,
            "this hub isn't paired with this machine",
        ),
    }
}

/// Compares two secrets in time that depends only on their lengths.
pub fn same_secret(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// What anyone may learn before pairing: enough to show the person which
/// machine they're about to add.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hello {
    pub hostname: String,
    pub sooth_version: String,
    pub api_version: u32,
}

async fn hello(State(s): State<ApiState>) -> Result<Json<Hello>, ApiError> {
    let facts = s.machine.facts().await?;
    Ok(Json(Hello {
        hostname: facts.hostname,
        sooth_version: facts.sooth_version,
        api_version: API_VERSION,
    }))
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PairRequest {
    pub code: String,
    /// What the hub calls itself, shown in this agent's log.
    pub hub_name: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Paired {
    pub permission: Permission,
    pub facts: Facts,
}

async fn pair(
    State(s): State<ApiState>,
    ConnectInfo(peer): ConnectInfo<Peer>,
    Json(req): Json<PairRequest>,
) -> Result<Json<Paired>, ApiError> {
    let fingerprint = caller(&peer)?;
    let hub = s
        .hubs
        .pair(&req.code, fingerprint, &req.hub_name)
        .map_err(|why| {
            tracing::warn!(addr = %peer.addr, "pairing refused: {}", why.message());
            ApiError(StatusCode::FORBIDDEN, why.message().into())
        })?;
    tracing::info!(
        hub = %hub.name,
        %fingerprint,
        permission = hub.permission.label(),
        "paired with a hub"
    );
    Ok(Json(Paired {
        permission: hub.permission,
        facts: s.machine.facts().await?,
    }))
}

async fn unpair(
    State(s): State<ApiState>,
    Extension(hub): Extension<TrustedHub>,
) -> Result<StatusCode, ApiError> {
    s.hubs.remove(&hub.fingerprint)?;
    tracing::info!(hub = %hub.name, "a hub unpaired itself");
    Ok(StatusCode::NO_CONTENT)
}

async fn announce_hub_key(
    State(s): State<ApiState>,
    Extension(hub): Extension<TrustedHub>,
    Json(choice): Json<KeyChoice>,
) -> Result<StatusCode, ApiError> {
    s.hubs
        .announce(&hub.fingerprint, choice.fingerprint)
        .map_err(|e| ApiError(StatusCode::CONFLICT, format!("{e:#}")))?;
    tracing::info!(hub = %hub.name, next = %choice.fingerprint, "a hub announced its next key");
    Ok(StatusCode::NO_CONTENT)
}

async fn info(State(s): State<ApiState>) -> Result<impl IntoResponse, ApiError> {
    let mut facts = s.machine.facts().await?;
    facts.update = Some(s.updater.policy());
    Ok(Json(facts))
}

/// This machine's changes as they happen. A hub that falls behind skips
/// what it missed; it re-reads the units on every change anyway.
async fn events(
    State(s): State<ApiState>,
) -> Sse<impl Stream<Item = Result<Event, std::convert::Infallible>>> {
    use futures_util::StreamExt;
    let mut shutdown = s.shutdown.clone();
    let stream = tokio_stream::wrappers::BroadcastStream::new(s.events.subscribe())
        .filter_map(|event| async move {
            let change = MachineChange::from_event(event.ok()?)?;
            Event::default().json_data(change).ok().map(Ok)
        })
        .take_until(async move {
            let _ = shutdown.wait_for(|done| *done).await;
        });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(EVENTS_KEEP_ALIVE))
}

#[derive(Deserialize)]
struct UnitsQuery {
    kinds: Option<String>,
}

/// `container,pod` -> those kinds; an unknown name is an error rather than
/// silently dropped, so a newer hub asking for a kind this agent doesn't
/// know hears about it.
fn parse_kinds(s: Option<&str>) -> Result<Vec<UnitKind>, AppError> {
    s.unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .map(|k| {
            UnitKind::from_extension(k).ok_or_else(|| {
                crate::quadlet::QuadletError::Validation(format!("unknown kind '{k}'")).into()
            })
        })
        .collect()
}

async fn units(
    State(s): State<ApiState>,
    Query(q): Query<UnitsQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let kinds = parse_kinds(q.kinds.as_deref())?;
    Ok(Json(s.machine.records(&kinds).await?))
}

async fn status(
    State(s): State<ApiState>,
    Path(file): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    Ok(Json(s.machine.status(&file).await?))
}

fn require_full(hub: &TrustedHub) -> Result<(), ApiError> {
    if hub.permission == Permission::ReadOnly {
        return Err(ApiError(
            StatusCode::FORBIDDEN,
            "this hub has read-only access to this machine".into(),
        ));
    }
    Ok(())
}

async fn act(
    State(s): State<ApiState>,
    Extension(hub): Extension<TrustedHub>,
    Path(file): Path<String>,
    action: Action,
) -> Result<Json<crate::systemd::UnitStatus>, ApiError> {
    require_full(&hub)?;
    tracing::info!(unit = %file, action = action.as_str(), hub = %hub.name, "agent API action");
    Ok(Json(s.machine.act(&file, action).await?))
}

/// A quadlet to create.
#[derive(Debug, Serialize, Deserialize)]
pub struct NewUnit {
    pub file_name: String,
    /// Blank for the quadlet folder's root.
    #[serde(default)]
    pub group: String,
    pub contents: String,
    /// A Container's or Build's environment variables.
    #[serde(default)]
    pub env: Vec<(String, String)>,
}

async fn create_unit(
    State(s): State<ApiState>,
    Extension(hub): Extension<TrustedHub>,
    Json(body): Json<NewUnit>,
) -> Result<StatusCode, ApiError> {
    require_full(&hub)?;
    s.machine
        .create_unit(&body.file_name, &body.group, &body.contents, &body.env)
        .await?;
    tracing::info!(unit = %body.file_name, group = %body.group, hub = %hub.name, "a hub created a unit");
    Ok(StatusCode::NO_CONTENT)
}

/// A quadlet's new text.
#[derive(Debug, Serialize, Deserialize)]
pub struct UnitContents {
    pub contents: String,
}

/// The group to file a quadlet under (blank for the root).
#[derive(Debug, Serialize, Deserialize)]
pub struct GroupChoice {
    pub group: String,
}

async fn write_unit(
    State(s): State<ApiState>,
    Extension(hub): Extension<TrustedHub>,
    Path(file): Path<String>,
    Json(body): Json<UnitContents>,
) -> Result<StatusCode, ApiError> {
    require_full(&hub)?;
    s.machine.write_unit(&file, &body.contents).await?;
    tracing::info!(unit = %file, hub = %hub.name, "a hub edited a unit");
    Ok(StatusCode::NO_CONTENT)
}

async fn move_unit(
    State(s): State<ApiState>,
    Extension(hub): Extension<TrustedHub>,
    Path(file): Path<String>,
    Json(body): Json<GroupChoice>,
) -> Result<StatusCode, ApiError> {
    require_full(&hub)?;
    s.machine.move_unit(&file, &body.group).await?;
    tracing::info!(unit = %file, group = %body.group, hub = %hub.name, "a hub moved a unit");
    Ok(StatusCode::NO_CONTENT)
}

/// A secret's value to store. Never logged: its `Debug` hides the value.
#[derive(Clone, Serialize, Deserialize)]
pub struct SecretValue {
    pub value: String,
    /// Overwrite one that's already there (otherwise that's refused).
    #[serde(default)]
    pub replace: bool,
    /// Then restart the units using it that are running or failed.
    #[serde(default)]
    pub restart: bool,
}

impl std::fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecretValue")
            .field("value", &"<hidden>")
            .field("replace", &self.replace)
            .field("restart", &self.restart)
            .finish()
    }
}

/// What saving a secret restarted, by unit file name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretRestarts {
    #[serde(default)]
    pub restarted: Vec<String>,
    /// Stopped on purpose, so left alone.
    #[serde(default)]
    pub skipped: Vec<String>,
    #[serde(default)]
    pub failed: Vec<String>,
}

async fn list_secrets(
    State(s): State<ApiState>,
) -> Result<Json<Vec<crate::secrets::SecretInfo>>, ApiError> {
    Ok(Json(s.machine.secrets().await?))
}

async fn set_secret(
    State(s): State<ApiState>,
    Extension(hub): Extension<TrustedHub>,
    Path(name): Path<String>,
    Json(body): Json<SecretValue>,
) -> Result<Json<SecretRestarts>, ApiError> {
    require_full(&hub)?;
    let restarts = s
        .machine
        .set_secret(&name, &body.value, body.replace, body.restart)
        .await?;
    // The name only -- never the value.
    tracing::info!(secret = %name, replace = body.replace, hub = %hub.name, "a hub set a secret");
    Ok(Json(restarts))
}

/// A host variable's new value.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostVarValue {
    pub value: String,
}

/// Whether the running manager took the change now; otherwise it applies at
/// the next login there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostVarApplied {
    pub live: bool,
}

async fn list_host_vars(
    State(s): State<ApiState>,
) -> Result<Json<Vec<crate::hostenv::HostVar>>, ApiError> {
    Ok(Json(s.machine.host_vars().await?))
}

async fn set_host_var(
    State(s): State<ApiState>,
    Extension(hub): Extension<TrustedHub>,
    Path(name): Path<String>,
    Json(body): Json<HostVarValue>,
) -> Result<Json<HostVarApplied>, ApiError> {
    require_full(&hub)?;
    let live = s.machine.set_host_var(&name, &body.value).await?;
    tracing::info!(var = %name, hub = %hub.name, "a hub set a host variable");
    Ok(Json(HostVarApplied { live }))
}

async fn unset_host_var(
    State(s): State<ApiState>,
    Extension(hub): Extension<TrustedHub>,
    Path(name): Path<String>,
) -> Result<Json<HostVarApplied>, ApiError> {
    require_full(&hub)?;
    let live = s.machine.unset_host_var(&name).await?;
    tracing::info!(var = %name, hub = %hub.name, "a hub removed a host variable");
    Ok(Json(HostVarApplied { live }))
}

/// A registry login to make. Never logged: its `Debug` hides the password.
/// (A registry name can hold a `/`, so it travels in the body, not the path.)
#[derive(Clone, Serialize, Deserialize)]
pub struct RegistryCredentials {
    pub registry: String,
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for RegistryCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RegistryCredentials")
            .field("registry", &self.registry)
            .field("username", &self.username)
            .field("password", &"<hidden>")
            .finish()
    }
}

/// The registry an action is about.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegistryChoice {
    pub registry: String,
}

async fn list_registries(
    State(s): State<ApiState>,
) -> Result<Json<Vec<crate::registries::RegistryLogin>>, ApiError> {
    Ok(Json(s.machine.registries().await?))
}

async fn registry_login(
    State(s): State<ApiState>,
    Extension(hub): Extension<TrustedHub>,
    Json(body): Json<RegistryCredentials>,
) -> Result<Json<crate::registries::LoginOutcome>, ApiError> {
    require_full(&hub)?;
    let outcome = s
        .machine
        .registry_login(&body.registry, &body.username, &body.password)
        .await?;
    // Never the password.
    tracing::info!(registry = %body.registry, hub = %hub.name, "a hub logged in to a registry");
    Ok(Json(outcome))
}

async fn registry_logout(
    State(s): State<ApiState>,
    Extension(hub): Extension<TrustedHub>,
    Json(body): Json<RegistryChoice>,
) -> Result<StatusCode, ApiError> {
    require_full(&hub)?;
    s.machine.registry_logout(&body.registry).await?;
    tracing::info!(registry = %body.registry, hub = %hub.name, "a hub logged out of a registry");
    Ok(StatusCode::NO_CONTENT)
}

async fn registry_make_permanent(
    State(s): State<ApiState>,
    Extension(hub): Extension<TrustedHub>,
    Json(body): Json<RegistryChoice>,
) -> Result<StatusCode, ApiError> {
    require_full(&hub)?;
    s.machine.registry_make_permanent(&body.registry).await?;
    tracing::info!(registry = %body.registry, hub = %hub.name, "a hub made a registry login permanent");
    Ok(StatusCode::NO_CONTENT)
}

/// A unit's environment file, as a copy elsewhere needs it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitEnv {
    /// Its variables in file order; empty when it has none, or its kind
    /// takes no environment file.
    #[serde(default)]
    pub vars: Vec<(String, String)>,
    /// What its `EnvironmentFile=` line names on that machine, so a copy can
    /// drop that line and point at its own file instead.
    #[serde(default)]
    pub reference: Option<String>,
}

/// Full access only: the values can be passwords.
async fn unit_env(
    State(s): State<ApiState>,
    Extension(hub): Extension<TrustedHub>,
    Path(file): Path<String>,
) -> Result<Json<UnitEnv>, ApiError> {
    require_full(&hub)?;
    Ok(Json(s.machine.unit_env(&file).await?))
}

async fn delete_unit(
    State(s): State<ApiState>,
    Extension(hub): Extension<TrustedHub>,
    Path(file): Path<String>,
) -> Result<StatusCode, ApiError> {
    require_full(&hub)?;
    s.machine.delete_unit(&file).await?;
    tracing::info!(unit = %file, hub = %hub.name, "a hub deleted a unit");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct LogsQuery {
    lines: Option<u32>,
}

async fn logs(
    State(s): State<ApiState>,
    Path(file): Path<String>,
    Query(q): Query<LogsQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let lines = q.lines.unwrap_or(200).clamp(1, MAX_LOG_LINES);
    Ok(Json(s.machine.logs(&file, lines).await?))
}

/// What an update did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateDone {
    /// The version running when it was asked.
    pub from: String,
    /// The version installed, which it restarts into; `None` when `from`
    /// is already the latest.
    pub to: Option<String>,
}

async fn update(
    State(s): State<ApiState>,
    Extension(hub): Extension<TrustedHub>,
) -> Result<Json<UpdateDone>, ApiError> {
    require_full(&hub)?;
    let from = env!("CARGO_PKG_VERSION").to_string();
    let to = match &s.updater {
        Updater::Releases {
            manager,
            restart,
            busy,
        } => {
            let repo = manager.config_snapshot().repo;
            let Ok(_held) = busy.try_lock() else {
                return Err(ApiError(
                    StatusCode::CONFLICT,
                    "this machine is already updating".into(),
                ));
            };
            tracing::info!(hub = %hub.name, %repo, "a hub asked for a sooth update");
            let to = crate::selfupdate::update_once(&repo, None, None).await?;
            if let Some(version) = &to {
                tracing::info!(%version, "sooth updated for a hub; restarting");
                let restart = restart.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(RESTART_AFTER).await;
                    restart.notify_one();
                });
            }
            to
        }
        #[cfg(test)]
        Updater::Fake { to, asked, .. } => {
            asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            to.clone()
        }
    };
    Ok(Json(UpdateDone { from, to }))
}

/// The update setting a hub chooses for this machine (`PUT /update`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct UpdateModeChoice {
    pub mode: UpdateMode,
}

async fn set_update_mode(
    State(s): State<ApiState>,
    Extension(hub): Extension<TrustedHub>,
    Json(choice): Json<UpdateModeChoice>,
) -> Result<Json<UpdatePolicy>, ApiError> {
    require_full(&hub)?;
    let policy = s.updater.set_mode(choice.mode)?;
    tracing::info!(hub = %hub.name, mode = choice.mode.as_str(), "a hub changed this machine's update setting");
    Ok(Json(policy))
}

/// The key this agent would switch to.
#[derive(Debug, Serialize, Deserialize)]
pub struct NextKey {
    pub fingerprint: Fingerprint,
    /// The other hubs paired with this machine: they pinned the old key, so
    /// each has to pair again once the new one is committed.
    pub other_hubs: Vec<String>,
}

/// The key a hub tells this agent to use.
#[derive(Debug, Serialize, Deserialize)]
pub struct KeyChoice {
    pub fingerprint: Fingerprint,
}

async fn next_key(
    State(s): State<ApiState>,
    Extension(hub): Extension<TrustedHub>,
) -> Result<Json<NextKey>, ApiError> {
    require_full(&hub)?;
    let fingerprint = s
        .key
        .begin()
        .map_err(|e| AppError::Remote(format!("couldn't make a new key: {e:#}")))?;
    let other_hubs = s
        .hubs
        .hubs()
        .into_iter()
        .filter(|h| h.fingerprint != hub.fingerprint)
        .map(|h| h.name)
        .collect();
    Ok(Json(NextKey {
        fingerprint,
        other_hubs,
    }))
}

async fn commit_key(
    State(s): State<ApiState>,
    Extension(hub): Extension<TrustedHub>,
    Json(choice): Json<KeyChoice>,
) -> Result<StatusCode, ApiError> {
    require_full(&hub)?;
    match s.key.commit(&choice.fingerprint) {
        Ok(()) => {
            tracing::info!(hub = %hub.name, "the hub committed a new key for this machine");
            Ok(StatusCode::NO_CONTENT)
        }
        Err(CommitRefused::Unknown) => Err(ApiError(
            StatusCode::CONFLICT,
            "that isn't the key this machine made; start the rotation again".into(),
        )),
        Err(CommitRefused::Failed(why)) => Err(ApiError(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("couldn't save the new key: {why}"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_secret_needs_an_exact_match() {
        assert!(same_secret("abc123", "abc123"));
        assert!(!same_secret("abc123", "abc124"));
        assert!(!same_secret("abc", "abc123"));
        assert!(!same_secret("", "x"));
    }

    #[test]
    fn kinds_parse_by_extension_and_refuse_unknown_ones() {
        assert_eq!(
            parse_kinds(Some("container, pod")).unwrap(),
            vec![UnitKind::Container, UnitKind::Pod]
        );
        assert!(parse_kinds(None).unwrap().is_empty());
        assert!(parse_kinds(Some("service")).is_err());
    }
}
