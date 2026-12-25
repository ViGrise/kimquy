//! Messages for the operator, posted to the address in `alerts.webhook`. A
//! message waits here until the address takes it, so one that was away for a
//! while misses nothing.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kimquy_catalog::CatalogId;
use serde_json::{Value, json};

use super::{Alert, Node};
use crate::{NodeError, VERSION, lock};

/// Most messages that wait; the oldest goes first.
const MOST: usize = 50;
/// How long the address may take to answer.
const TIMEOUT: Duration = Duration::from_secs(30);

/// The messages that wait.
#[derive(Default)]
pub(super) struct Outbox {
  waiting: Mutex<VecDeque<Value>>,
  sending: AtomicBool,
  /// Whether the last message could not be sent, which the logs tell once.
  failing: AtomicBool,
}

/// A message in the form that programs read, and in words under the names that
/// chat services take: `text` for Slack, Mattermost and Google Chat, and
/// `content` for Discord.
fn message(event: &str, words: String, details: Value) -> Value {
  json!({ "event": event, "text": words, "content": words, "details": details })
}

fn details_of(alert: &Alert, name: &str) -> Value {
  json!({
    "catalog": alert.catalog.to_string(),
    "name": name,
    "holders": alert.holders,
    "needed": alert.needed,
    "belowTarget": alert.below_target,
    "needsSource": alert.needs_source,
  })
}

impl Outbox {
  fn add(&self, message: Value) {
    let mut waiting = lock(&self.waiting);
    if waiting.len() >= MOST {
      waiting.pop_front();
    }
    waiting.push_back(message);
  }

  /// A catalog this node publishes became short of holders.
  pub(super) fn weak_catalog(&self, alert: &Alert, name: &str) {
    let words = format!(
      "Kimquy: the catalog {name:?} has {} of the {} holders it needs, {} files below their target and {} that only an external source can rebuild.",
      alert.holders, alert.needed, alert.below_target, alert.needs_source
    );
    self.add(message("catalogWeak", words, details_of(alert, name)));
  }

  /// A catalog that was short of holders has enough.
  pub(super) fn recovered_catalog(&self, catalog: CatalogId, name: &str) {
    let words = format!("Kimquy: the catalog {name:?} has enough holders again.");
    let details = json!({ "catalog": catalog.to_string(), "name": name });
    self.add(message("catalogRecovered", words, details));
  }

  /// A newer release is out.
  pub(super) fn new_release(&self, version: &str) {
    let words = format!("Kimquy: release {version} is out, and this node runs {VERSION}.");
    let details = json!({ "version": version, "current": VERSION });
    self.add(message("newRelease", words, details));
  }

  /// Posts what waits, the oldest first, until `post` fails.
  fn send(&self, post: impl Fn(&Value) -> Result<(), String>) {
    loop {
      let Some(message) = lock(&self.waiting).front().cloned() else {
        return;
      };
      if let Err(error) = post(&message) {
        if !self.failing.swap(true, Ordering::Relaxed) {
          tracing::warn!(error, "alerts.webhook takes no messages; they wait");
        }
        return;
      }
      self.failing.store(false, Ordering::Relaxed);
      let mut waiting = lock(&self.waiting);
      // A full outbox may have dropped it meanwhile.
      if waiting.front() == Some(&message) {
        waiting.pop_front();
      }
    }
  }
}

impl Node {
  /// Posts the messages that wait, beside the upkeep rounds.
  pub(super) fn send_messages(&self) -> Result<(), NodeError> {
    let Some(url) = self.config().webhook()? else {
      // Messages from before an address is named are old news.
      lock(&self.outbox.waiting).clear();
      return Ok(());
    };
    let Some(http) = self.outside_http(true)? else {
      return Ok(());
    };
    if lock(&self.outbox.waiting).is_empty() || self.outbox.sending.swap(true, Ordering::AcqRel) {
      return Ok(());
    }
    let outbox = Arc::clone(&self.outbox);
    // The runtime waits for its own blocking threads when it stops.
    std::thread::spawn(move || {
      outbox.send(|message| {
        let body = message.to_string();
        http
          .post_json(&url, &body, TIMEOUT)
          .map_err(|e| e.to_string())
      });
      outbox.sending.store(false, Ordering::Release);
    });
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn messages_wait_for_an_address_that_is_away_and_go_in_order() {
    let outbox = Outbox::default();
    let alert = Alert {
      catalog: CatalogId([7; 32]),
      holders: 12,
      needed: 40,
      below_target: 3,
      needs_source: 1,
    };
    outbox.weak_catalog(&alert, "Sóng");
    outbox.new_release("9.0.0");
    outbox.send(|_| Err("away".into()));
    assert_eq!(lock(&outbox.waiting).len(), 2);

    let taken = Mutex::new(Vec::new());
    outbox.send(|message| {
      lock(&taken).push(message.clone());
      Ok(())
    });
    assert!(lock(&outbox.waiting).is_empty());
    let taken = lock(&taken);
    assert_eq!(taken[0]["event"], "catalogWeak");
    assert_eq!(taken[0]["details"]["holders"], 12);
    assert_eq!(taken[0]["text"], taken[0]["content"]);
    assert_eq!(taken[1]["details"]["version"], "9.0.0");
  }

  #[test]
  fn a_message_is_posted_as_json() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/hook", listener.local_addr()?);
    let server = std::thread::spawn(move || -> std::io::Result<(String, Vec<u8>)> {
      let (mut stream, _) = listener.accept()?;
      let mut reader = BufReader::new(stream.try_clone()?);
      let (mut head, mut length) = (String::new(), 0);
      loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let lower = line.to_ascii_lowercase();
        if let Some(value) = lower.strip_prefix("content-length:") {
          length = value.trim().parse().unwrap_or(0);
        }
        if line.trim().is_empty() {
          break;
        }
        head.push_str(&lower);
      }
      let mut body = vec![0; length];
      reader.read_exact(&mut body)?;
      stream.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")?;
      Ok((head, body))
    });
    let http = kimquy_sources::HttpSource::with_local_addresses();
    http.post_json(&url, r#"{"event":"newRelease"}"#, TIMEOUT)?;
    let (head, body) = server.join().map_err(|_| "the server failed")??;
    assert!(head.starts_with("post /hook"), "{head}");
    assert!(head.contains("content-type: application/json"), "{head}");
    assert_eq!(body, br#"{"event":"newRelease"}"#);
    Ok(())
  }

  #[test]
  fn a_full_outbox_drops_the_oldest() {
    let outbox = Outbox::default();
    for n in 0..=MOST {
      outbox.new_release(&n.to_string());
    }
    let waiting = lock(&outbox.waiting);
    assert_eq!(waiting.len(), MOST);
    assert_eq!(waiting[0]["details"]["version"], "1");
  }
}
