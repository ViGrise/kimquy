//! Limits on the bytes a node serves on the fetch protocol: in total, to
//! every peer that is not an audited holder together, and to each such peer.
//! Audited holders draw on the total alone, so readers that fetch much
//! cannot hold up the shards that healing needs.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Peers whose next send time the per-peer limit remembers before it drops
/// those that are idle.
const PEERS_KEPT: usize = 4096;

/// Serving rates in bytes per second; 0 for no limit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ServeLimits {
  /// `serve.upload_rate`: everything the node serves.
  pub upload_rate: u64,
  /// `serve.reader_rate`: everything served to peers that are not audited
  /// holders, together.
  pub reader_rate: u64,
  /// `serve.peer_rate`: what is served to each peer that is not an audited
  /// holder.
  pub peer_rate: u64,
}

/// When the next bytes at a rate may go out.
#[derive(Debug, Clone, Copy)]
struct Rate {
  next: Instant,
}

impl Rate {
  /// Books `bytes` at `rate` and returns when they may start.
  fn book(&mut self, rate: u64, bytes: usize, now: Instant) -> Instant {
    let start = self.next.max(now);
    self.next = start + Duration::from_secs_f64(bytes as f64 / rate as f64);
    start
  }
}

fn idle(now: Instant) -> Rate {
  Rate { next: now }
}

/// Paces responses to the [`ServeLimits`].
#[derive(Debug)]
pub(crate) struct Limiter {
  limits: ServeLimits,
  total: Mutex<Rate>,
  readers: Mutex<Rate>,
  peers: Mutex<HashMap<[u8; 32], Rate>>,
}

impl Limiter {
  pub(crate) fn new(limits: ServeLimits) -> Self {
    let now = Instant::now();
    Self {
      limits,
      total: Mutex::new(idle(now)),
      readers: Mutex::new(idle(now)),
      peers: Mutex::new(HashMap::new()),
    }
  }

  /// When `bytes` for `peer` may go out; `holder` says whether the peer is
  /// an audited holder.
  pub(crate) fn book(&self, peer: [u8; 32], holder: bool, bytes: usize) -> Instant {
    let now = Instant::now();
    let mut start = now;
    if self.limits.upload_rate > 0 {
      let mut total = self.total.lock().unwrap_or_else(|p| p.into_inner());
      start = start.max(total.book(self.limits.upload_rate, bytes, now));
    }
    if holder {
      return start;
    }
    if self.limits.reader_rate > 0 {
      let mut readers = self.readers.lock().unwrap_or_else(|p| p.into_inner());
      start = start.max(readers.book(self.limits.reader_rate, bytes, now));
    }
    if self.limits.peer_rate > 0 {
      let mut peers = self.peers.lock().unwrap_or_else(|p| p.into_inner());
      if peers.len() >= PEERS_KEPT {
        peers.retain(|_, rate| rate.next > now);
      }
      let rate = peers.entry(peer).or_insert_with(|| idle(now));
      start = start.max(rate.book(self.limits.peer_rate, bytes, now));
    }
    start
  }

  /// Waits until `bytes` for `peer` may go out.
  pub(crate) async fn wait(&self, peer: [u8; 32], holder: bool, bytes: usize) {
    let start = self.book(peer, holder, bytes);
    tokio::time::sleep_until(start.into()).await;
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn readers_wait_for_their_share_while_holders_draw_on_the_total() {
    let limiter = Limiter::new(ServeLimits {
      upload_rate: 4_000_000,
      reader_rate: 1_000_000,
      peer_rate: 500_000,
    });
    let start = Instant::now();
    let after = |at: Instant| at.saturating_duration_since(start);
    // One reader at its own rate: the second megabyte waits two seconds.
    limiter.book([1; 32], false, 1_000_000);
    assert!(after(limiter.book([1; 32], false, 1_000_000)) >= Duration::from_millis(1900));
    // Another reader shares the readers' rate: two megabytes already went.
    assert!(after(limiter.book([2; 32], false, 1_000)) >= Duration::from_millis(1900));
    // A holder waits only for the total: 2 MB at 4 MB/s.
    let holder = after(limiter.book([3; 32], true, 1_000));
    assert!(holder < Duration::from_millis(600), "{holder:?}");
  }
}
