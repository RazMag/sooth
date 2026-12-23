//! `GET /api/events`: everything about all machines, then what changes.

use std::sync::Arc;

use axum::Extension;
use axum::extract::State;
use axum::response::sse::{KeepAlive, Sse};
use axum::response::{IntoResponse, sse};
use futures_util::{Stream, StreamExt, stream};
use host::Follower;

use crate::auth::Session;
use crate::types::{Event, Machine, Update};
use crate::{App, MachineId};

pub(crate) async fn events(
    State(app): State<Arc<App>>,
    Extension(session): Extension<Arc<Session>>,
) -> impl IntoResponse {
    let shutdown = app.shutdown.clone();
    // It would otherwise go on for as long as the page is open: after logging
    // out, and when sooth wants to stop.
    let end = async move {
        tokio::select! {
            () = session.over() => {}
            () = shutdown.cancelled() => {}
        }
    };
    let events = all(app.machines.follow())
        .map(|event| sse::Event::default().json_data(event))
        .take_until(Box::pin(end));
    // Tells nginx not to collect them first.
    let headers = [("x-accel-buffering", "no")];
    (headers, Sse::new(events).keep_alive(KeepAlive::default()))
}

fn all(followers: Vec<(MachineId, Follower)>) -> impl Stream<Item = Event> {
    // Taken from the followers, so that their first update fits on it.
    let machines = followers
        .iter()
        .map(|(id, follower)| Machine::new(id.clone(), follower.snapshot()))
        .collect();
    let first = stream::once(async { Event::Snapshot { machines } });
    let updates = followers.into_iter().map(|(id, follower)| {
        let next = async |(id, mut follower): (MachineId, Follower)| {
            let update = follower.next().await?;
            Some((
                Event::Update(Box::new(Update::new(id.clone(), &update))),
                (id, follower),
            ))
        };
        stream::unfold((id, follower), next).boxed()
    });
    first.chain(stream::select_all(updates))
}
