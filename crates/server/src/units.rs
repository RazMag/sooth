//! One unit: `/api/machines/{machine}/units/{file}` and what is below it.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::header;
use axum::response::IntoResponse;
use axum::{Extension, Json};
use futures_util::{Stream, StreamExt, stream};
use host::journal::{self, Logs};
use host::model::LiveUnit;
use host::{Machine, Result};

use crate::App;
use crate::auth::Session;
use crate::error::ApiError;
use crate::events::respond;
use crate::types::{ErrorCode, LogEvent, UnitDetails};

/// How much of the past a log begins with.
const LINES: u32 = 500;

type Address = Path<(String, String)>;

/// The unit as it was last seen, also when its machine is offline.
fn find<'a>(app: &'a App, address: &Address) -> Result<(&'a Machine, Arc<LiveUnit>), ApiError> {
    let Path((machine, file)) = address;
    let not_found = |message| ApiError::new(ErrorCode::NotFound, message);
    let found = app
        .machines
        .get(machine)
        .ok_or_else(|| not_found(format!("there is no machine called {machine}")))?;
    let snapshot = found.snapshot();
    let mut units = snapshot.units.values();
    let unit = units
        .find(|live| live.unit.name.as_str() == file)
        .ok_or_else(|| not_found(format!("there is no {file} on {machine}")))?;
    Ok((found, unit.clone()))
}

pub(crate) async fn unit(
    State(app): State<Arc<App>>,
    address: Address,
) -> Result<impl IntoResponse, ApiError> {
    let (_, unit) = find(&app, &address)?;
    // It can hold passwords, so no browser should keep it.
    let headers = [(header::CACHE_CONTROL, "no-store")];
    Ok((headers, Json(UnitDetails::from(unit.as_ref()))))
}

/// The end of the log, then every new line. A browser can't read the answer
/// if a stream is refused, so what goes wrong is said in the stream.
pub(crate) async fn logs(
    State(app): State<Arc<App>>,
    Extension(session): Extension<Arc<Session>>,
    address: Address,
) -> Result<impl IntoResponse, ApiError> {
    let (machine, unit) = find(&app, &address)?;
    let logs = async { machine.transport()?.follow_logs(&unit.service, LINES).await };
    let events = match logs.await {
        Ok(logs) => batches(lines(logs)).left_stream(),
        Err(why) => stream::iter([LogEvent::failed(&why)]).right_stream(),
    };
    Ok(respond(&app, session, events))
}

fn lines(logs: Logs) -> impl Stream<Item = Result<journal::LogLine>> {
    stream::unfold(logs, async |mut logs| {
        Some((logs.next().await.transpose()?, logs))
    })
}

/// Lines that are there at the same time go together: the page would otherwise
/// be drawn anew for each.
fn batches(lines: impl Stream<Item = Result<journal::LogLine>>) -> impl Stream<Item = LogEvent> {
    let ended = stream::iter([LogEvent::Failed {
        message: "the log ended".to_string(),
    }]);
    let events = lines.ready_chunks(LINES as usize).flat_map(|chunk| {
        let (mut lines, mut failed) = (Vec::new(), None);
        for line in chunk {
            match line {
                Ok(line) => lines.push(line.into()),
                Err(why) => failed = Some(LogEvent::failed(&why)),
            }
        }
        let lines = (!lines.is_empty()).then_some(LogEvent::Lines { lines });
        stream::iter(lines.into_iter().chain(failed))
    });
    // The page stops at the first failure, so only that one counts.
    events.chain(ended)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn lines_come_together_and_then_the_reason_it_ended() {
        let line = |message: &str| journal::LogLine {
            time: 1_700_000_000_123_456,
            run: Some("r1".to_string()),
            program: "web".to_string(),
            message: message.to_string(),
        };
        let given = [Ok(line("a")), Ok(line("b")), Err(host::Error::Offline)];
        let events: Vec<_> = batches(stream::iter(given)).collect().await;
        let events = serde_json::to_value(events).unwrap();
        assert_eq!(events[0]["type"], "lines");
        assert_eq!(events[0]["lines"].as_array().unwrap().len(), 2);
        assert_eq!(events[0]["lines"][1]["message"], "b");
        assert_eq!(events[0]["lines"][1]["time"], 1_700_000_000_123_u64);
        assert_eq!(events[1]["type"], "failed");
        assert_eq!(events[1]["message"], host::Error::Offline.to_string());
    }
}
