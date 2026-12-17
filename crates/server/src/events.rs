//! The event stream (design §06, row "Server and screens": progress over server-sent
//! events). A client opens `GET /events` and is told what changes as it happens: a
//! `hello` when it connects, then events such as `job` (a scheduled job ran) and
//! `settings` (the file was read again). A later package publishes its own through
//! [`Events::publish`].
//!
//! A stream says when it may have missed something, so a screen reads again rather
//! than show what is stale: `hello` on each connection, because changes made before
//! then were never sent to it, and `lagged` with how many events it missed when it
//! fell behind the server.

use std::convert::Infallible;

use axum::extract::State;
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use futures_util::stream::{self, Stream, StreamExt};
use serde::Serialize;
use tokio::sync::broadcast;

use crate::Shared;

/// One event: its name and its data.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Event {
    pub kind: String,
    pub data: serde_json::Value,
}

/// Where events are published. A client that falls behind skips what it missed and is
/// told so with a `lagged` event.
#[derive(Clone, Debug)]
pub struct Events(broadcast::Sender<Event>);

impl Default for Events {
    fn default() -> Events {
        Events(broadcast::channel(256).0)
    }
}

impl Events {
    /// Send an event to every open stream. With none open, it goes nowhere.
    pub fn publish(&self, kind: &str, data: serde_json::Value) {
        let _ = self.0.send(Event {
            kind: kind.to_owned(),
            data,
        });
    }

    pub(crate) fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.0.subscribe()
    }
}

/// `GET /events`. The stream ends when the server stops.
pub(crate) async fn stream(
    State(shared): State<Shared>,
) -> Sse<impl Stream<Item = Result<SseEvent, Infallible>>> {
    let hello = SseEvent::default()
        .event("hello")
        .data(serde_json::json!({ "version": shared.info().version }).to_string());
    let receiver = shared.events().subscribe();
    let later = stream::unfold(receiver, |mut receiver| async move {
        let event = next(&mut receiver).await?;
        let sse = SseEvent::default()
            .event(&event.kind)
            .data(event.data.to_string());
        Some((Ok(sse), receiver))
    });
    let events = stream::once(async { Ok(hello) })
        .chain(later)
        .take_until(shared.stopping());
    Sse::new(events).keep_alive(KeepAlive::default())
}

/// What a stream sends next: the next event, or `lagged` with how many it missed.
async fn next(receiver: &mut broadcast::Receiver<Event>) -> Option<Event> {
    match receiver.recv().await {
        Ok(event) => Some(event),
        Err(broadcast::error::RecvError::Lagged(missed)) => Some(Event {
            kind: "lagged".to_owned(),
            data: serde_json::json!({ "missed": missed }),
        }),
        Err(broadcast::error::RecvError::Closed) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run<T>(f: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(f)
    }

    #[test]
    fn a_stream_that_falls_behind_is_told_how_much_it_missed_then_goes_on() {
        let events = Events::default();
        let mut receiver = events.subscribe();
        // More than the stream holds, before it reads one.
        for n in 0..300 {
            events.publish("add", serde_json::json!({ "n": n }));
        }
        run(async {
            assert_eq!(
                next(&mut receiver).await,
                Some(Event {
                    kind: "lagged".into(),
                    data: serde_json::json!({ "missed": 44 }),
                })
            );
            let after = next(&mut receiver).await.unwrap();
            assert_eq!(
                (after.kind.as_str(), &after.data),
                ("add", &serde_json::json!({ "n": 44 }))
            );
        });
    }
}
