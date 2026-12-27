//! `/api/ssh/…`: whether a machine can be reached, and which key it has. For
//! machines that sooth doesn't have yet, and those whose key isn't known.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use host::files::Files;
use host::{Error, Machine, SshHost, Transport};

use crate::App;
use crate::api::Json;
use crate::error::ApiError;
use crate::types::{ErrorCode, HostKey, LinkProblem, SshAddress, Tested, TrustKey};

pub(crate) fn host(ssh: &str) -> Result<SshHost, ApiError> {
    SshHost::parse(ssh).ok_or_else(|| {
        let message = format!("{ssh:?} isn't a host ssh can connect to");
        ApiError::new(ErrorCode::BadRequest, message)
    })
}

/// `POST /api/ssh/test`: tries all that sooth needs. That it doesn't work is an
/// answer too, and not an error.
pub(crate) async fn test(
    State(app): State<Arc<App>>,
    Json(SshAddress { ssh }): Json<SshAddress>,
) -> Result<axum::Json<Tested>, ApiError> {
    // It isn't closed afterwards, but by itself after a minute: another machine
    // may use the same connection.
    let files = Files::new(Transport::ssh(host(&ssh)?)?);
    let found = tokio::select! {
        found = Machine::look(&files) => found,
        () = app.shutdown.cancelled() => Err(Error::Offline),
    };
    Ok(axum::Json(match found {
        Ok(found) => Tested::Works {
            facts: (&found.facts).into(),
            quadlets: found.quadlets,
        },
        Err(why) => Tested::Failed {
            problem: LinkProblem::from(&why),
            message: why.to_string(),
        },
    }))
}

/// `POST /api/ssh/key`: the key it shows now. Nothing trusts it yet.
pub(crate) async fn key(
    Json(SshAddress { ssh }): Json<SshAddress>,
) -> Result<axum::Json<HostKey>, ApiError> {
    let key = host::HostKey::of(&host(&ssh)?).await?;
    Ok(axum::Json(HostKey {
        kind: key.kind,
        fingerprint: key.fingerprint,
    }))
}

/// `PUT /api/ssh/key`: trusts it from now on, if it's still the same one. `ssh`
/// does so too, as it's in `known_hosts` then.
pub(crate) async fn trust(
    Json(TrustKey { ssh, fingerprint }): Json<TrustKey>,
) -> Result<StatusCode, ApiError> {
    host::HostKey::trust(&host(&ssh)?, &fingerprint).await?;
    tracing::info!(%ssh, %fingerprint, "trusts a machine's key");
    Ok(StatusCode::NO_CONTENT)
}
