//! How sooth itself is set up. What can be changed here counts at once, and is written to
//! `config.toml`. The rest is read when sooth starts.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode};
use sync::mirror;

use crate::api::{Json, secret};
use crate::auth::hash_password;
use crate::beside::bad;
use crate::config_file::with_settings;
use crate::error::ApiError;
use crate::types::{Author, ErrorCode, SetAuthor, SetChecks, SetPassword, Settings};
use crate::updates::LEAST;
use crate::{App, Config};

/// What sooth goes by now.
pub(crate) struct Current {
    pub(crate) secure: bool,
    address: SocketAddr,
    quadlets: Option<String>,
    idle: u64,
    config: String,
    /// In seconds.
    keep: AtomicU64,
    password_hash: Mutex<String>,
}

/// Without the password's hash.
impl std::fmt::Debug for Current {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Current").finish_non_exhaustive()
    }
}

impl Current {
    pub(crate) fn new(config: &Config) -> Self {
        let quadlets = config.quadlet_dir.as_ref();
        Self {
            secure: config.cookie_secure,
            address: config.bind_addr,
            quadlets: quadlets.map(|dir| dir.display().to_string()),
            idle: config.session_idle_timeout_secs,
            config: config.path.display().to_string(),
            // v1 may have asked more often.
            keep: AtomicU64::new(config.image_tags.poll_interval_secs.max(LEAST)),
            password_hash: Mutex::new(config.auth_password_hash.clone()),
        }
    }

    /// For how long an answer of a registry counts.
    pub(crate) fn keep(&self) -> Duration {
        Duration::from_secs(self.keep.load(Ordering::Relaxed))
    }

    /// The path of `config.toml`.
    pub(crate) fn config(&self) -> &str {
        &self.config
    }

    pub(crate) fn password_hash(&self) -> String {
        let hash = self.password_hash.lock();
        hash.unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// `GET /api/settings`
pub(crate) async fn read(State(app): State<Arc<App>>) -> axum::Json<Settings> {
    let own = app.repos.author();
    let own_author = own.is_some();
    let author = match own {
        Some(author) => author,
        None => mirror::Author::of_git().await,
    };
    let now = &app.settings;
    axum::Json(Settings {
        version: env!("CARGO_PKG_VERSION").to_string(),
        config: now.config.clone(),
        address: now.address.to_string(),
        quadlets: now.quadlets.clone(),
        idle: now.idle,
        secure: now.secure,
        check_hours: now.keep().as_secs().div_ceil(60 * 60),
        author: Author {
            name: author.name,
            email: author.email,
        },
        own_author,
    })
}

/// Shorter ones are quickly guessed.
const SHORTEST: usize = 8;

/// `PUT /api/settings/password`: logs out all other browsers.
pub(crate) async fn set_password(
    State(app): State<Arc<App>>,
    ConnectInfo(from): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(SetPassword { old, new }): Json<SetPassword>,
) -> Result<StatusCode, ApiError> {
    app.has_password(from.ip(), old).await?;
    if new.chars().count() < SHORTEST {
        return Err(bad(format!(
            "the new password needs at least {SHORTEST} characters"
        )));
    }
    let internal = |e: String| ApiError::new(ErrorCode::Internal, e);
    let hash = tokio::task::spawn_blocking(move || hash_password(&new)).await;
    let hash = hash.map_err(|e| internal(e.to_string()))?;
    let hash = hash.map_err(|e| internal(e.to_string()))?;
    let (to_write, expected) = (hash.clone(), hash.clone());
    let change = move |text: &str| {
        let setting = ("auth_password_hash", Some(to_write.into()));
        with_settings(text, None, [setting])
    };
    let is_it = move |config: &Config| config.auth_password_hash == expected;
    app.machines.configure(change, is_it).await?;
    let current = app.settings.password_hash.lock();
    *current.unwrap_or_else(PoisonError::into_inner) = hash;
    if let Some(mine) = secret(&headers) {
        app.sessions.end_others(mine);
    }
    tracing::info!(from = %from.ip(), "the password was changed");
    Ok(StatusCode::NO_CONTENT)
}

/// `PUT /api/settings/checks`: for how long an answer of a registry counts.
pub(crate) async fn set_checks(
    State(app): State<Arc<App>>,
    Json(SetChecks { hours }): Json<SetChecks>,
) -> Result<StatusCode, ApiError> {
    // A year is as good as never.
    if !(1..=24 * 365).contains(&hours) {
        return Err(bad("it has to be between an hour and a year".to_string()));
    }
    let secs = hours * 60 * 60;
    let value = i64::try_from(secs).map_err(|e| bad(e.to_string()))?;
    let change = move |text: &str| {
        let setting = ("poll_interval_secs", Some(value.into()));
        with_settings(text, Some("image_tags"), [setting])
    };
    let is_it = move |config: &Config| config.image_tags.poll_interval_secs == secs;
    app.machines.configure(change, is_it).await?;
    app.settings.keep.store(secs, Ordering::Relaxed);
    Ok(StatusCode::NO_CONTENT)
}

/// `PUT /api/settings/author`: who commits are made as.
pub(crate) async fn set_author(
    State(app): State<Arc<App>>,
    Json(SetAuthor { author }): Json<SetAuthor>,
) -> Result<StatusCode, ApiError> {
    let author = author.map(|Author { name, email }| mirror::Author {
        name: name.trim().to_string(),
        email: email.trim().to_string(),
    });
    if author.as_ref().is_some_and(|author| !author.is_valid()) {
        let message = "git needs a name and an email address, without < and >";
        return Err(bad(message.to_string()));
    }
    let (name, email) = match author.clone() {
        Some(author) => (Some(author.name.into()), Some(author.email.into())),
        None => (None, None),
    };
    let change =
        move |text: &str| with_settings(text, Some("git"), [("name", name), ("email", email)]);
    let expected = author.clone();
    let is_it = move |config: &Config| config.git.author() == expected;
    app.machines.configure(change, is_it).await?;
    app.repos.set_author(author);
    Ok(StatusCode::NO_CONTENT)
}
