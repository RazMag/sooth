//! The routes under `/api`. The interface answers all others.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{ConnectInfo, FromRequest, Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use tokio_util::sync::CancellationToken;
use tower_http::trace::TraceLayer;

use crate::activity;
use crate::alerts;
use crate::auth::{Attempts, Sessions, is_password};
use crate::backups;
use crate::beside;
use crate::commits;
use crate::error::ApiError;
use crate::events::events;
use crate::folders;
use crate::looks;
use crate::machines;
use crate::renew;
use crate::repos::Repos;
use crate::settings::{self, Current};
use crate::ssh;
use crate::supplies;
use crate::switch;
use crate::syncs;
use crate::timers;
use crate::types::{ErrorCode, Login};
use crate::units::{act, act_on_all, answers, check, create, logs, relocate, remove, save, unit};
use crate::updates;
use crate::v1;
use crate::web::web;
use crate::{Config, Machines};

const COOKIE: &str = "sooth";
/// Every request that changes something needs it, with any value. A page from
/// elsewhere can't send it: browsers ask us first, and we never agree.
const CSRF_HEADER: &str = "x-sooth-csrf";

/// What all requests share.
#[derive(Debug)]
pub struct App {
    pub(crate) machines: Machines,
    pub(crate) sessions: Sessions,
    pub(crate) repos: Repos,
    pub(crate) shutdown: CancellationToken,
    attempts: Attempts,
    pub(crate) settings: Current,
}

impl App {
    /// `shutdown` ends what would otherwise go on for ever.
    pub fn new(config: &Config, machines: Machines, shutdown: CancellationToken) -> Self {
        Self {
            machines,
            repos: Repos::new(&config.path, config.git.author()),
            sessions: Sessions::new(Duration::from_secs(config.session_idle_timeout_secs)),
            shutdown,
            attempts: Attempts::default(),
            settings: Current::new(config),
        }
    }

    pub async fn stop(self) {
        self.machines.stop().await;
    }

    /// Fails if it isn't the password, or if there were too many wrong ones from there.
    pub(crate) async fn has_password(
        &self,
        from: IpAddr,
        password: String,
    ) -> Result<(), ApiError> {
        self.attempts
            .begin(from)
            .map_err(ApiError::too_many_attempts)?;
        let hash = self.settings.password_hash();
        let right = tokio::task::spawn_blocking(move || is_password(&hash, &password));
        let right = right
            .await
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
        if !right {
            tracing::warn!(%from, "wrong password");
            let message = "that isn't the password";
            return Err(ApiError::new(ErrorCode::WrongPassword, message));
        }
        self.attempts.succeeded(from);
        Ok(())
    }

    fn cookie(&self, secret: &str, max_age: u32) -> String {
        let secure = if self.settings.secure { "; Secure" } else { "" };
        format!("{COOKIE}={secret}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}")
    }
}

/// Has to be served with the address of who is asking (`ConnectInfo`).
pub fn router(app: Arc<App>) -> Router {
    // New routes belong here. The others are open to everyone.
    let for_users = Router::new()
        .route("/api/events", get(events))
        .route("/api/session", get(session).delete(logout))
        .route("/api/actions", post(act_on_all))
        .route("/api/settings", get(settings::read))
        .route("/api/settings/password", put(settings::set_password))
        .route("/api/settings/checks", put(settings::set_checks))
        .route("/api/settings/author", put(settings::set_author))
        .route("/api/updates/renew", post(renew::renew))
        .route("/api/ssh/test", post(ssh::test))
        .route("/api/ssh/key", post(ssh::key).put(ssh::trust))
        .route("/api/machines", post(machines::add))
        .route("/api/machines/{machine}", delete(machines::remove))
        .route("/api/machines/{machine}/retry", post(machines::retry))
        .route("/api/machines/{machine}/linger", post(machines::linger))
        .route("/api/machines/{machine}/usage", get(machines::usage))
        .route(
            "/api/machines/{machine}/secrets",
            post(supplies::add_secret)
                .put(supplies::replace_secret)
                .delete(supplies::remove_secret),
        )
        .route(
            "/api/machines/{machine}/secrets/value",
            post(supplies::secret_value),
        )
        .route(
            "/api/machines/{machine}/registries",
            post(supplies::log_in).delete(supplies::log_out),
        )
        .route(
            "/api/machines/{machine}/variables",
            post(supplies::add_variable)
                .put(supplies::replace_variable)
                .delete(supplies::remove_variable),
        )
        .route(
            "/api/machines/{machine}/units/{file}",
            get(unit).put(save).delete(remove),
        )
        .route("/api/machines/{machine}/units", post(create))
        .route("/api/machines/{machine}/units/{file}/check", post(check))
        .route("/api/machines/{machine}/units/{file}/move", post(relocate))
        .route("/api/machines/{machine}/units/{file}/actions", post(act))
        .route("/api/machines/{machine}/units/{file}/logs", get(logs))
        .route(
            "/api/machines/{machine}/units/{file}/answers",
            post(answers),
        )
        .route(
            "/api/machines/{machine}/units/{file}/env",
            get(beside::env)
                .post(beside::add_env)
                .delete(beside::remove_env),
        )
        .route(
            "/api/machines/{machine}/files",
            put(beside::save).delete(beside::remove),
        )
        .route(
            "/api/machines/{machine}/alerts",
            get(alerts::read).put(alerts::set).delete(alerts::remove),
        )
        .route("/api/machines/{machine}/alerts/test", post(alerts::test))
        .route("/api/machines/{machine}/timers", get(timers::read))
        .route("/api/machines/{machine}/v1", get(v1::read))
        .route("/api/machines/{machine}/activity", get(activity::read))
        .route(
            "/api/machines/{machine}/units/{file}/look",
            get(looks::look),
        )
        .route(
            "/api/machines/{machine}/units/{file}/generated",
            get(looks::generated),
        )
        .route(
            "/api/machines/{machine}/units/{file}/boot",
            post(looks::at_boot),
        )
        .route(
            "/api/machines/{machine}/syncs",
            get(syncs::read).post(syncs::add),
        )
        .route("/api/machines/{machine}/syncs/key", post(syncs::key))
        .route(
            "/api/machines/{machine}/syncs/{file}",
            put(syncs::set).delete(syncs::remove),
        )
        .route("/api/machines/{machine}/syncs/{file}/run", post(syncs::run))
        .route(
            "/api/machines/{machine}/syncs/{file}/edits",
            get(commits::edits).post(commits::settle),
        )
        .route(
            "/api/machines/{machine}/syncs/{file}/access",
            get(commits::access).put(commits::set_access),
        )
        .route("/api/machines/{machine}/commits/look", post(commits::look))
        .route(
            "/api/machines/{machine}/syncs/{file}/commits/{commit}",
            get(commits::brought),
        )
        .route(
            "/api/machines/{machine}/units/{file}/history",
            get(commits::history),
        )
        .route(
            "/api/machines/{machine}/backups",
            get(backups::read)
                .post(backups::make)
                .delete(backups::remove),
        )
        .route(
            "/api/machines/{machine}/backups/restore",
            post(backups::restore),
        )
        .route(
            "/api/machines/{machine}/backups/folder",
            put(backups::set_folder),
        )
        .route(
            "/api/machines/{machine}/volumes/{volume}/size",
            get(backups::size),
        )
        .route("/api/updates/switch", post(switch::switch))
        .route("/api/machines/{machine}/updates", get(updates::read))
        .route(
            "/api/machines/{machine}/updates/check",
            post(updates::check_again),
        )
        .route("/api/machines/{machine}/updates/run", post(updates::run))
        .route(
            "/api/machines/{machine}/updates/timer",
            put(updates::set_timer),
        )
        .route(
            "/api/machines/{machine}/units/{file}/updates",
            post(updates::suggest),
        )
        .route(
            "/api/machines/{machine}/units/{file}/series",
            get(updates::check_series),
        )
        .route("/api/machines/{machine}/defaults", get(beside::defaults))
        .route("/api/machines/{machine}/files/check", post(beside::check))
        .route("/api/machines/{machine}/folders", delete(folders::remove))
        .route(
            "/api/machines/{machine}/folders/check",
            post(folders::check),
        )
        .route(
            "/api/machines/{machine}/folders/move",
            post(folders::rename),
        )
        .route_layer(middleware::from_fn_with_state(app.clone(), only_users));
    Router::new()
        .route("/api/session", post(login))
        .route("/healthz", get(StatusCode::OK))
        .merge(for_users)
        .fallback_service(web().with_state(app.clone()))
        .layer(middleware::from_fn(only_own_pages))
        .layer(TraceLayer::new_for_http())
        .with_state(app)
}

/// `axum::Json`, with our errors.
#[derive(FromRequest)]
#[from_request(via(axum::Json), rejection(ApiError))]
pub(crate) struct Json<T>(pub(crate) T);

pub(crate) fn secret(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find_map(|(name, value)| (name == COOKIE).then_some(value))
}

async fn only_users(
    State(app): State<Arc<App>>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let session = secret(request.headers()).and_then(|s| app.sessions.find(s));
    let session = session.ok_or_else(|| ApiError::new(ErrorCode::NotLoggedIn, "please log in"))?;
    request.extensions_mut().insert(session);
    Ok(next.run(request).await)
}

async fn only_own_pages(request: Request, next: Next) -> Result<Response, ApiError> {
    let reads = [Method::GET, Method::HEAD].contains(request.method());
    if !reads && !request.headers().contains_key(CSRF_HEADER) {
        let message = format!("the header {CSRF_HEADER} is missing");
        return Err(ApiError::new(ErrorCode::NoCsrfHeader, message));
    }
    Ok(next.run(request).await)
}

/// Whether one is logged in: [`only_users`] has the answer.
async fn session() -> StatusCode {
    StatusCode::NO_CONTENT
}

async fn login(
    State(app): State<Arc<App>>,
    ConnectInfo(from): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(Login { password }): Json<Login>,
) -> Result<impl IntoResponse, ApiError> {
    let from = from.ip();
    app.has_password(from, password).await?;
    if let Some(old) = secret(&headers) {
        app.sessions.end(old);
    }
    tracing::info!(%from, "logged in");
    // The server decides when it's over. The browser only has to keep it.
    let year = 365 * 24 * 60 * 60;
    let cookie = app.cookie(&app.sessions.begin(), year);
    Ok((StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]))
}

async fn logout(State(app): State<Arc<App>>, headers: HeaderMap) -> impl IntoResponse {
    if let Some(secret) = secret(&headers) {
        app.sessions.end(secret);
    }
    let cookie = app.cookie("", 0);
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)])
}
