//! `GET /api/events`: everything about all machines, then what changes. And
//! what all event streams have in common.

use std::sync::Arc;

use axum::Extension;
use axum::extract::State;
use axum::response::sse::{KeepAlive, Sse};
use axum::response::{IntoResponse, Response, sse};
use futures_util::{Stream, StreamExt, stream};
use host::Follower;
use serde::Serialize;
use tokio::sync::watch;

use crate::auth::Session;
use crate::machines::List;
use crate::types::{Event, Machine, Update};
use crate::{App, MachineId};

pub(crate) async fn events(
    State(app): State<Arc<App>>,
    Extension(session): Extension<Arc<Session>>,
) -> impl IntoResponse {
    respond(&app, session, all(app.machines.list()))
}

/// An event stream as an answer. All of them have to be sent with this: a
/// stream would otherwise go on for as long as the page is open, after logging
/// out and when sooth wants to stop.
pub(crate) fn respond<T: Serialize>(
    app: &App,
    session: Arc<Session>,
    events: impl Stream<Item = T> + Send + 'static,
) -> Response {
    let shutdown = app.shutdown.clone();
    let end = async move {
        tokio::select! {
            () = session.over() => {}
            () = shutdown.cancelled() => {}
        }
    };
    let events = events
        .map(|event| sse::Event::default().json_data(event))
        .take_until(Box::pin(end))
        .boxed();
    // Tells nginx not to collect them first.
    let headers = [("x-accel-buffering", "no")];
    (headers, Sse::new(events).keep_alive(KeepAlive::default())).into_response()
}

/// A machine that was added or removed changes everything: a new snapshot says
/// so in the simplest way.
fn all(list: watch::Receiver<List>) -> impl Stream<Item = Event> {
    let next = async |mut list: watch::Receiver<List>| {
        let machines = list.borrow_and_update().clone();
        let mut later = list.clone();
        let changed = async move {
            if later.changed().await.is_err() {
                // Nobody is left to change it.
                std::future::pending().await
            }
        };
        Some((of(&machines).take_until(Box::pin(changed)), list))
    };
    stream::unfold(list, next).flatten()
}

/// One snapshot, and then the updates, for as long as it's read.
fn of(list: &List) -> impl Stream<Item = Event> + use<> {
    let followers: Vec<_> = list
        .iter()
        .map(|(id, one)| (id.clone(), one.ssh.clone(), one.machine.follow()))
        .collect();
    // Taken from the followers, so that their first update fits on it.
    let machines = followers
        .iter()
        .map(|(id, ssh, follower)| Machine::new(id.clone(), ssh.clone(), follower.snapshot()))
        .collect();
    let first = stream::once(async { Event::Snapshot { machines } });
    let updates = followers.into_iter().map(|(id, _, follower)| {
        let next = async |(id, mut follower): (MachineId, Follower)| {
            let update = follower.next().await?;
            Some((
                Event::Update(Box::new(Update::new(id.clone(), &update))),
                (id, follower),
            ))
        };
        stream::unfold((id, follower), next).boxed()
    });
    first
        .chain(stream::select_all(updates))
        .chain(stream::pending())
}
