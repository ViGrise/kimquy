//! Looks once a day whether a newer release of Kimquy is out, and tells the
//! operator. It installs nothing. A node that hides its address asks only
//! through `sources.http.proxy`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::{Node, now};
use crate::{NodeError, VERSION, lock};

/// Where the project publishes its releases, the latest one.
const LATEST: &str = "https://api.github.com/repos/ViGrise/kimquy/releases/latest";
/// Seconds between two looks.
const EVERY: u64 = 24 * 60 * 60;
/// Seconds between a look that failed and the next.
const RETRY: u64 = 60 * 60;
/// Most bytes the answer may take.
const LIMIT: u64 = 1 << 20;
/// How long the answer may take.
const TIMEOUT: Duration = Duration::from_secs(60);

/// What the node knows of releases.
#[derive(Default)]
pub(super) struct Releases {
  /// The time from which the node may look again.
  next: Arc<Mutex<u64>>,
  /// The newest release, when it is newer than this program.
  newer: Arc<Mutex<Option<String>>>,
}

/// The three numbers of a release such as `v2.1.0`. Others, such as releases
/// for tests, have none.
fn numbers(version: &str) -> Option<[u64; 3]> {
  let version = version.strip_prefix('v').unwrap_or(version);
  let parts: Vec<u64> = version
    .split('.')
    .map(|part| part.parse().ok())
    .collect::<Option<_>>()?;
  parts.try_into().ok()
}

/// The release that `answer` of GitHub names, without its `v`, when it is newer
/// than `current`.
fn newer_than(current: &str, answer: &[u8]) -> Result<Option<String>, String> {
  let answer: serde_json::Value = serde_json::from_slice(answer).map_err(|e| e.to_string())?;
  let tag = answer["tag_name"].as_str().ok_or("it names no release")?;
  let latest = numbers(tag).ok_or_else(|| format!("{tag:?} is no version"))?;
  let [major, minor, patch] = latest;
  Ok((Some(latest) > numbers(current)).then(|| format!("{major}.{minor}.{patch}")))
}

impl Node {
  /// The newest release, when it is newer than this program.
  pub(super) fn newer_release(&self) -> Option<String> {
    lock(&self.releases.newer).clone()
  }

  /// Looks for a newer release when `releases.check` asks for it and the last
  /// look is a day old. The look runs beside the upkeep rounds.
  pub(super) fn look_for_release(&self) -> Result<(), NodeError> {
    let config = self.config();
    if !config.checks_releases()? {
      *lock(&self.releases.next) = 0;
      *lock(&self.releases.newer) = None;
      return Ok(());
    }
    let Some(http) = self.outside_http(false)? else {
      return Ok(());
    };
    {
      let mut next = lock(&self.releases.next);
      if now() < *next {
        return Ok(());
      }
      // An answer puts the next look off for a day.
      *next = now() + RETRY;
    }
    let newer = Arc::clone(&self.releases.newer);
    let outbox = Arc::clone(&self.outbox);
    let changed = Arc::clone(&self.changed);
    let next = Arc::clone(&self.releases.next);
    // The runtime waits for its own blocking threads when it stops.
    std::thread::spawn(move || {
      let found = http
        .get(LATEST, LIMIT, TIMEOUT)
        .map_err(|e| e.to_string())
        .and_then(|answer| newer_than(VERSION, &answer));
      match found {
        Ok(found) => {
          *lock(&next) = now() + EVERY;
          let before = std::mem::replace(&mut *lock(&newer), found.clone());
          if let Some(version) = found.filter(|version| before.as_ref() != Some(version)) {
            tracing::info!(version, current = VERSION, "A new release of Kimquy is out");
            outbox.new_release(&version);
            changed.notify_one();
          }
        }
        Err(error) => tracing::debug!(error, "The latest release is not known"),
      }
    });
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_a_release_after_this_one_is_told() {
    let answer = |tag: &str| format!(r#"{{"tag_name":"{tag}","draft":false}}"#).into_bytes();
    let newer = |tag| newer_than("2.9.0", &answer(tag));
    assert_eq!(newer("v2.10.0"), Ok(Some("2.10.0".into())));
    assert_eq!(newer("v3.0.0"), Ok(Some("3.0.0".into())));
    assert_eq!(newer("v2.9.0"), Ok(None));
    assert_eq!(newer("v2.8.12"), Ok(None));
    for tag in ["v3.0.0-rc.1", "v3", "<b>", ""] {
      assert!(newer(tag).is_err(), "{tag}");
    }
    assert!(newer_than("2.9.0", b"rate limited").is_err());
  }
}
