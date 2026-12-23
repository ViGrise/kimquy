//! Bounds on the answers a node keeps in memory at a time. A peer may ask for
//! many shards at once and read the answers slowly, or not at all, so each
//! answer takes its part of a budget before it is read from the store.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// The unit the budget is counted in.
const UNIT: usize = 1024;
/// Bytes of answers to readers, and as many again to audited holders, so
/// readers cannot hold up healing.
const POOL: usize = 256 << 20;
/// Bytes of answers to one peer.
const PEER: usize = 128 << 20;
/// Peers known before those without an answer under way are forgotten.
const PEERS_KEPT: usize = 1024;

/// The memory for answers.
#[derive(Debug)]
pub(crate) struct Budget {
  readers: Arc<Semaphore>,
  holders: Arc<Semaphore>,
  peers: Mutex<HashMap<[u8; 32], Weak<Semaphore>>>,
}

/// What one answer takes of the budget, until it is dropped.
pub(crate) struct Share {
  pool: Option<OwnedSemaphorePermit>,
  peer: Option<OwnedSemaphorePermit>,
}

impl Budget {
  pub(crate) fn new() -> Self {
    let pool = || Arc::new(Semaphore::new(POOL / UNIT));
    Self {
      readers: pool(),
      holders: pool(),
      peers: Mutex::default(),
    }
  }

  fn peer(&self, key: [u8; 32]) -> Arc<Semaphore> {
    let mut peers = self.peers.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(known) = peers.get(&key).and_then(Weak::upgrade) {
      return known;
    }
    if peers.len() >= PEERS_KEPT {
      peers.retain(|_, peer| peer.strong_count() > 0);
    }
    let fresh = Arc::new(Semaphore::new(PEER / UNIT));
    peers.insert(key, Arc::downgrade(&fresh));
    fresh
  }

  /// Waits for room for an answer of at most `most` bytes to `peer`;
  /// `holder` says whether the peer is an audited holder.
  pub(crate) async fn share(&self, peer: [u8; 32], holder: bool, most: usize) -> Share {
    let units = u32::try_from(most.min(PEER).div_ceil(UNIT)).unwrap_or(u32::MAX);
    let pool = if holder { &self.holders } else { &self.readers };
    // The peer's own part first, so its requests wait among themselves. The
    // semaphores are never closed, which is all that could fail.
    let peer = self.peer(peer).acquire_many_owned(units).await.ok();
    let pool = Arc::clone(pool).acquire_many_owned(units).await.ok();
    Share { pool, peer }
  }
}

impl Share {
  /// Gives back what the answer does not need, now that its size is known.
  pub(crate) fn shrink(&mut self, bytes: usize) {
    for permit in [&mut self.pool, &mut self.peer].into_iter().flatten() {
      let extra = permit.num_permits().saturating_sub(bytes.div_ceil(UNIT));
      drop(permit.split(extra));
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::time::Duration;

  #[tokio::test]
  async fn one_peer_takes_its_part_and_no_more() {
    let budget = Budget::new();
    let shard = 16 << 20;
    let mut taken = Vec::new();
    for _ in 0..PEER / shard {
      taken.push(budget.share([1; 32], false, shard).await);
    }
    let soon = Duration::from_millis(50);
    let more = tokio::time::timeout(soon, budget.share([1; 32], false, shard)).await;
    assert!(more.is_err(), "the peer has its part");
    let other = tokio::time::timeout(soon, budget.share([2; 32], false, shard)).await;
    assert!(other.is_ok(), "other peers have theirs");
    // A small answer gives back what it asked for too much.
    taken[0].shrink(1000);
    let more = tokio::time::timeout(soon, budget.share([1; 32], false, shard / 2)).await;
    assert!(more.is_ok());
  }
}
