//! Limits on the bytes a node serves on the fetch protocol: in total, to
//! every peer that is not an audited holder together, and to each such peer.
//! Audited holders draw on the total alone, so readers that fetch much
//! cannot hold up the shards that healing needs. While readers queue, the
//! ones that proved work ([`crate::work`]) go ahead of the ones that did not.

use std::collections::HashMap;
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};

use crate::work::{Offer, QUEUE_BITS};

/// Peers whose next send time the per-peer limit remembers before it drops
/// those that are idle.
const PEERS_KEPT: usize = 4096;

/// Limits on what a node serves. Rates are in bytes per second, and 0 is no
/// limit.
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
  /// `serve.work_bits`: zero bits of the work that gives a reader its full
  /// share while readers queue; 0 asks for none. Needs `reader_rate`.
  pub work_bits: u32,
  /// `serve.peer_requests`: requests a peer that is not an audited holder
  /// may make in a minute before it is banned. Needs `ban_time`.
  pub peer_requests: u64,
  /// `serve.ban_time`: seconds a peer is turned away after repeated
  /// malformed messages or too many requests; 0 bans nobody.
  pub ban_time: u64,
}

/// Length of the readers' queue from which work is asked for.
const BUSY: Duration = Duration::from_secs(1);

/// Share of `serve.reader_rate` for readers without work while readers
/// queue: one part of this many.
const UNPAID_PART: u64 = 4;

/// Bytes one proof of work pays for.
pub(crate) const WORK_BYTES: u64 = 64 << 20;

/// How many minutes an offer stays valid.
const OFFER_MINUTES: u64 = 2;

/// What a reader's work has paid for.
#[derive(Debug, Clone, Copy, Default)]
struct Credit {
  bytes: u64,
  /// Proofs taken from the reader, so each is taken once.
  proofs: u64,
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
  /// Replaced whole when the operator changes the limits of a running node.
  limits: RwLock<ServeLimits>,
  total: Mutex<Rate>,
  readers: Mutex<Rate>,
  peers: Mutex<HashMap<[u8; 32], Rate>>,
  /// What readers without work share while readers queue.
  unpaid: Mutex<Rate>,
  credits: Mutex<HashMap<[u8; 32], Credit>>,
  /// Makes offers that only this node can have made.
  secret: [u8; 32],
}

impl Limiter {
  pub(crate) fn new(limits: ServeLimits) -> Self {
    let now = Instant::now();
    Self {
      limits: RwLock::new(limits),
      total: Mutex::new(idle(now)),
      readers: Mutex::new(idle(now)),
      peers: Mutex::new(HashMap::new()),
      unpaid: Mutex::new(idle(now)),
      credits: Mutex::new(HashMap::new()),
      secret: iroh::SecretKey::generate().to_bytes(),
    }
  }

  fn limits(&self) -> ServeLimits {
    *self.limits.read().unwrap_or_else(|p| p.into_inner())
  }

  /// Paces what goes out from now on to `limits`.
  pub(crate) fn set(&self, limits: ServeLimits) {
    *self.limits.write().unwrap_or_else(|p| p.into_inner()) = limits;
  }

  /// How long the readers' queue is.
  fn queue(&self, now: Instant) -> Duration {
    let readers = self.readers.lock().unwrap_or_else(|p| p.into_inner());
    readers.next.saturating_duration_since(now)
  }

  fn challenge(&self, peer: &[u8; 32], minute: u64, bits: u32, proofs: u64) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new_keyed(&self.secret);
    hasher.update(peer);
    hasher.update(&minute.to_le_bytes());
    hasher.update(&bits.to_le_bytes());
    hasher.update(&proofs.to_le_bytes());
    *hasher.finalize().as_bytes()
  }

  fn credit(&self, peer: &[u8; 32]) -> Credit {
    let credits = self.credits.lock().unwrap_or_else(|p| p.into_inner());
    credits.get(peer).copied().unwrap_or_default()
  }

  /// The work `peer` is asked for at `minute`, while readers queue: one bit
  /// more each time the queue doubles. `None` when its place costs nothing.
  pub(crate) fn offer(&self, peer: &[u8; 32], minute: u64) -> Option<Offer> {
    let limits = self.limits();
    let queue = self.queue(Instant::now());
    let credit = self.credit(peer);
    if limits.work_bits == 0 || queue < BUSY || credit.bytes > 0 {
      return None;
    }
    let more = (queue.as_secs() / BUSY.as_secs()).ilog2().min(QUEUE_BITS);
    let bits = limits.work_bits + more;
    Some(Offer {
      challenge: self.challenge(peer, minute, bits, credit.proofs),
      minute,
      bits,
    })
  }

  /// Takes a proof of `peer`, once, for an offer this node made at most
  /// [`OFFER_MINUTES`] before `minute`.
  pub(crate) fn accept(&self, peer: &[u8; 32], offer: &Offer, nonce: u64, minute: u64) -> bool {
    let fresh = offer.minute <= minute && minute - offer.minute <= OFFER_MINUTES;
    let mut credits = self.credits.lock().unwrap_or_else(|p| p.into_inner());
    if credits.len() >= PEERS_KEPT {
      credits.retain(|_, credit| credit.bytes > 0);
    }
    let proofs = credits.get(peer).map_or(0, |credit| credit.proofs);
    let made = self.challenge(peer, offer.minute, offer.bits, proofs) == offer.challenge;
    if !fresh || !made || !offer.solved_by(peer, nonce) {
      return false;
    }
    let credit = credits.entry(*peer).or_default();
    credit.bytes += WORK_BYTES;
    credit.proofs += 1;
    true
  }

  /// Spends the credit of `peer` on `bytes`; whether it had any.
  fn spend(&self, peer: &[u8; 32], bytes: usize) -> bool {
    let mut credits = self.credits.lock().unwrap_or_else(|p| p.into_inner());
    match credits.get_mut(peer) {
      Some(credit) if credit.bytes > 0 => {
        credit.bytes = credit.bytes.saturating_sub(bytes as u64);
        true
      }
      _ => false,
    }
  }

  /// When `bytes` for `peer` may go out; `holder` says whether the peer is
  /// an audited holder.
  pub(crate) fn book(&self, peer: [u8; 32], holder: bool, bytes: usize) -> Instant {
    let now = Instant::now();
    let limits = self.limits();
    let mut start = now;
    if limits.upload_rate > 0 {
      let mut total = self.total.lock().unwrap_or_else(|p| p.into_inner());
      start = start.max(total.book(limits.upload_rate, bytes, now));
    }
    if holder {
      return start;
    }
    if limits.reader_rate > 0 {
      let queued = limits.work_bits > 0 && self.queue(now) >= BUSY;
      if queued && !self.spend(&peer, bytes) {
        // Readers without work wait in a queue of their own, so they take no
        // place from the others.
        let rate = (limits.reader_rate / UNPAID_PART).max(1);
        let mut unpaid = self.unpaid.lock().unwrap_or_else(|p| p.into_inner());
        return start.max(unpaid.book(rate, bytes, now));
      }
      let mut readers = self.readers.lock().unwrap_or_else(|p| p.into_inner());
      start = start.max(readers.book(limits.reader_rate, bytes, now));
    }
    if limits.peer_rate > 0 {
      let mut peers = self.peers.lock().unwrap_or_else(|p| p.into_inner());
      if peers.len() >= PEERS_KEPT {
        peers.retain(|_, rate| rate.next > now);
      }
      let rate = peers.entry(peer).or_insert_with(|| idle(now));
      start = start.max(rate.book(limits.peer_rate, bytes, now));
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
      ..ServeLimits::default()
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

  #[test]
  fn work_buys_a_place_once_and_only_while_readers_queue() -> Result<(), &'static str> {
    let limiter = Limiter::new(ServeLimits {
      reader_rate: 1_000_000,
      work_bits: 6,
      ..ServeLimits::default()
    });
    let (worker, idler) = ([1; 32], [2; 32]);
    assert_eq!(limiter.offer(&worker, 100), None, "nobody waits");
    // Readers took ten seconds of the rate before anyone queued.
    limiter.book([9; 32], false, 10_000_000);
    let offer = limiter
      .offer(&worker, 100)
      .ok_or("a busy node offers work")?;
    assert_eq!(
      offer.bits, 9,
      "a queue of ten seconds asks for three bits more"
    );
    let nonce = offer.solve(&worker).ok_or("no solution")?;
    let easier = Offer {
      bits: 1,
      ..offer.clone()
    };
    assert!(!limiter.accept(&worker, &easier, nonce, 100));
    assert!(
      !limiter.accept(&idler, &offer, nonce, 100),
      "made for another"
    );
    assert!(!limiter.accept(&worker, &offer, nonce, 103), "too old");
    assert!(limiter.accept(&worker, &offer, nonce, 101));
    assert!(!limiter.accept(&worker, &offer, nonce, 101), "taken once");

    // Many keys without work share a quarter of the rate.
    let start = Instant::now();
    let after = |at: Instant| at.saturating_duration_since(start);
    for key in 10..30 {
      limiter.book([key; 32], false, 1_000_000);
    }
    let unpaid = after(limiter.book(idler, false, 1_000));
    assert!(unpaid >= Duration::from_secs(79), "{unpaid:?}");
    let paid = after(limiter.book(worker, false, 1_000));
    assert!(paid < Duration::from_secs(11), "{paid:?}");
    Ok(())
  }
}
