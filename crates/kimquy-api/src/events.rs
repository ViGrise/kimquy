//! Tells a browser at once that the node did something, so its page asks again
//! instead of waiting for its next look. The events carry nothing else.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderName, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures_util::Stream;
use kimquy_node::Guests;
use tokio::sync::watch;

use crate::http::{Server, failure};

/// The least time between two events. What happens meanwhile is in the next.
const REST: Duration = Duration::from_millis(300);

/// How often a line goes out while nothing happens, so proxies keep the
/// connection.
const ALIVE: Duration = Duration::from_secs(20);

/// Ends the streams of a server that stops, which would never end themselves.
#[derive(Clone)]
pub(crate) struct Streams(watch::Sender<bool>);

impl Default for Streams {
  fn default() -> Self {
    Self(watch::Sender::new(false))
  }
}

impl Streams {
  pub(crate) fn stop(&self) {
    self.0.send_replace(true);
  }
}

/// A stream with an event for each change, the first at the next one.
pub(crate) async fn stream(State(server): State<Server>) -> Response {
  let Some(changes) = server.api.changes() else {
    return failure(StatusCode::NOT_FOUND, "this node tells no changes");
  };
  let stopped = server.streams.0.subscribe();
  let events =
    futures_util::stream::unfold((changes, stopped), async |(mut changes, mut stopped)| {
      tokio::select! {
        changed = changes.changed() => changed.ok()?,
        _ = stopped.wait_for(|stopped| *stopped) => return None,
      }
      tokio::select! {
        () = tokio::time::sleep(REST) => {}
        _ = stopped.wait_for(|stopped| *stopped) => return None,
      }
      changes.borrow_and_update();
      Some((changed(), (changes, stopped)))
    });
  told(events)
}

/// A stream for the page of a guest, told only of what guests see.
pub(crate) async fn for_guests(State(guests): State<Arc<Guests>>) -> Response {
  let changes = match guests.listen() {
    Ok(changes) => changes,
    Err(e) => return crate::guest::refusal(&e),
  };
  told(futures_util::stream::unfold(
    changes,
    async |mut changes| {
      changes.next().await?;
      Some((changed(), changes))
    },
  ))
}

type Told = Result<Event, Infallible>;

fn changed() -> Told {
  Ok(Event::default().data("changed"))
}

fn told(events: impl Stream<Item = Told> + Send + 'static) -> Response {
  let stream = Sse::new(events).keep_alive(KeepAlive::new().interval(ALIVE));
  // nginx holds answers back to send them in larger parts otherwise.
  let at_once = (HeaderName::from_static("x-accel-buffering"), "no");
  ([at_once], stream).into_response()
}
