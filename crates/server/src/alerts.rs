//! Messages a machine sends when something fails. It sends them itself; sooth only
//! sets that up.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use host::alerts::Target;

use crate::App;
use crate::api::Json;
use crate::beside::bad;
use crate::error::ApiError;
use crate::types::{AlertTarget, Alerts, SetAlerts};
use crate::units::change;

/// `GET /api/machines/{machine}/alerts`: read from the machine, as nothing else
/// needs it.
pub(crate) async fn read(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let alerts = app.machines.find(&id)?.alerts().await?;
    let headers = [(header::CACHE_CONTROL, "no-store")];
    Ok((headers, axum::Json(Alerts::from(alerts))))
}

/// `PUT /api/machines/{machine}/alerts`: turns them on, or sends them elsewhere.
pub(crate) async fn set(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Json(SetAlerts { to }): Json<SetAlerts>,
) -> Result<StatusCode, ApiError> {
    let target =
        |AlertTarget { kind, url, token }| Target::new(kind.into(), &url, token.as_deref());
    let to = to.map(target).transpose();
    let to = to.map_err(|why| bad(why.to_string()))?;
    let machine = app.machines.find(&id)?;
    let work = async move { Ok(machine.set_alerts(to.as_ref()).await?) };
    change(&app, id, "set up alerts", String::new(), work).await
}

/// `DELETE /api/machines/{machine}/alerts`.
pub(crate) async fn remove(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let machine = app.machines.find(&id)?;
    let work = async move { Ok(machine.remove_alerts().await?) };
    change(&app, id, "turn off alerts", String::new(), work).await
}

/// `POST /api/machines/{machine}/alerts/test`: sends a message, and answers when
/// it was taken.
pub(crate) async fn test(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    app.machines.find(&id)?.test_alert().await?;
    Ok(StatusCode::NO_CONTENT)
}
