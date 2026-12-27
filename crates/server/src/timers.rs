//! What a machine starts by the clock.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};

use crate::App;
use crate::error::ApiError;
use crate::types::Timer;

/// `GET /api/machines/{machine}/timers`: read from the machine, because nothing
/// else needs them and they change with every run.
pub(crate) async fn read(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<Json<Vec<Timer>>, ApiError> {
    let timers = app.machines.find(&id)?.timers().await?;
    Ok(Json(timers.into_iter().map(Timer::from).collect()))
}
