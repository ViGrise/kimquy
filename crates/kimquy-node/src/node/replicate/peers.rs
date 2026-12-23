//! Connections to holders and their claims, kept for the length of one round.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kimquy_content::{BlockSize, ContentId};
use kimquy_erasure::{HeldShards, ShardId};
use kimquy_net::{Peer, Route};
use tokio::sync::OnceCell;

use super::{PEER_TIMEOUT, SHARD_TIMEOUT};
use crate::node::{Flow, Node, lock};

/// Bytes per second below which a holder is too slow to send large shards.
const SLOWEST: u64 = 256 << 10;

/// How long a shard takes from a holder that readers queue for.
const SLOW: Duration = Duration::from_secs(2);

/// A value that the first to need it finds, while others wait for it.
type Found<T> = Arc<OnceCell<Option<Arc<T>>>>;

/// How long a holder that could not be reached is left alone. A round may take
/// days, and a link that was down for a moment comes back.
const TRY_AGAIN: Duration = Duration::from_secs(60);

/// A holder this round called, or tried to.
#[derive(Clone)]
struct Called {
  peer: Found<Peer>,
  at: Instant,
  /// Whether nothing more is asked of it this round.
  given_up: bool,
}

impl Called {
  fn now() -> Self {
    Self {
      peer: Found::default(),
      at: Instant::now(),
      given_up: false,
    }
  }

  /// Whether to call again: the connection closed, or the last try is a while
  /// ago.
  fn is_over(&self) -> bool {
    match self.peer.get() {
      Some(Some(peer)) => peer.connection().close_reason().is_some(),
      Some(None) => !self.given_up && self.at.elapsed() > TRY_AGAIN,
      None => false,
    }
  }
}

/// What each holder says it holds of a file.
type Claims = HashMap<[u8; 32], Found<HeldShards>>;

/// Connections opened during one round, and what holders said they hold.
/// Work that runs side by side shares them.
pub(in crate::node) struct Peers<'a> {
  node: &'a Node,
  open: Mutex<HashMap<[u8; 32], Called>>,
  held: Mutex<HashMap<ContentId, Claims>>,
  /// Holders whose location this round already looked up.
  observed: Mutex<HashSet<[u8; 32]>>,
  /// Shards that may be on their way from one holder at a time, which share
  /// its link.
  at_once: u32,
  /// What the shards are fetched for.
  flow: Flow,
}

impl<'a> Peers<'a> {
  pub(in crate::node) fn new(node: &'a Node) -> Self {
    Self::sharing(node, 1, Flow::Holding)
  }

  /// For work that fetches up to `at_once` shards side by side for `flow`.
  pub(in crate::node) fn sharing(node: &'a Node, at_once: u32, flow: Flow) -> Self {
    Self {
      node,
      open: Mutex::default(),
      held: Mutex::default(),
      observed: Mutex::default(),
      at_once,
      flow,
    }
  }

  pub(super) async fn get(&self, key: [u8; 32]) -> Option<Arc<Peer>> {
    let found = {
      let mut open = lock(&self.open);
      let called = open.entry(key).or_insert_with(Called::now);
      if called.is_over() {
        *called = Called::now();
      }
      Arc::clone(&called.peer)
    };
    let connect = async {
      let public_key = iroh::PublicKey::from_bytes(&key).ok()?;
      let connected = tokio::time::timeout(PEER_TIMEOUT, self.node.network.connect(public_key));
      connected.await.ok()?.ok().map(Arc::new)
    };
    found.get_or_init(|| connect).await.clone()
  }

  /// Asks the holder `key` nothing more this round.
  fn give_up(&self, key: [u8; 32]) {
    let given_up = Called {
      peer: Arc::new(OnceCell::new_with(Some(None))),
      at: Instant::now(),
      given_up: true,
    };
    lock(&self.open).insert(key, given_up);
  }

  /// Whether the holder `key` was reached this round, once it was tried.
  pub(in crate::node) fn reached(&self, key: &[u8; 32]) -> Option<bool> {
    lock(&self.open).get(key)?.peer.get().map(Option::is_some)
  }

  /// How the connection to the holder `key` reaches it, while there is one.
  pub(in crate::node) fn route(&self, key: &[u8; 32]) -> Option<Route> {
    lock(&self.open).get(key)?.peer.get()?.as_ref()?.route()
  }

  /// Drops what holders said they hold of `content`, once the work on the
  /// file is done, so a round over a large catalog keeps the claims of a few
  /// files at a time.
  pub(in crate::node) fn forget_claims(&self, content: &ContentId) {
    lock(&self.held).remove(content);
  }

  /// The shards of `content` the holder `key` says it holds, or `None` when
  /// it does not answer.
  pub(in crate::node) async fn held(
    &self,
    key: [u8; 32],
    content: ContentId,
  ) -> Option<Arc<HeldShards>> {
    let found = {
      let mut held = lock(&self.held);
      Arc::clone(held.entry(content).or_default().entry(key).or_default())
    };
    let ask = async {
      let peer = self.get(key).await?;
      let answer = peer.held(&content.0, PEER_TIMEOUT).await.ok();
      // After an exchange, when a direct path has had time to open.
      if lock(&self.observed).insert(key) {
        self.node.observe(key, &peer).await;
      }
      answer.map(Arc::new)
    };
    found.get_or_init(|| ask).await.clone()
  }

  /// Shard `id` of `len` bytes from the holder `key`, when it matches
  /// `hash`. A holder that takes longer than [`shard_timeout`] is asked
  /// nothing more this round.
  pub(in crate::node) async fn shard(
    &self,
    key: [u8; 32],
    id: ShardId,
    hash: &[u8; 32],
    len: u64,
  ) -> Option<Vec<u8>> {
    let most = shard_timeout(len, self.at_once);
    self.shard_within(key, id, hash, most, most).await
  }

  /// [`Peers::shard`] for a reader that turns elsewhere at `deadline`, if
  /// it has one, but waits at least [`PEER_TIMEOUT`].
  pub(in crate::node) async fn shard_before(
    &self,
    key: [u8; 32],
    id: ShardId,
    hash: &[u8; 32],
    len: u64,
    deadline: Option<Instant>,
  ) -> Option<Vec<u8>> {
    let most = shard_timeout(len, self.at_once);
    let patience = deadline.map_or(most, |deadline| {
      deadline
        .saturating_duration_since(Instant::now())
        .clamp(PEER_TIMEOUT, most)
    });
    self.shard_within(key, id, hash, patience, most).await
  }

  async fn shard_within(
    &self,
    key: [u8; 32],
    id: ShardId,
    hash: &[u8; 32],
    patience: Duration,
    most: Duration,
  ) -> Option<Vec<u8>> {
    let asked = Instant::now();
    let peer = self.get(key).await?;
    let answer = tokio::time::timeout(patience, peer.shard(id)).await;
    if answer.is_err() && patience >= most {
      self.give_up(key);
      return None;
    }
    if asked.elapsed() >= SLOW
      && let Ok(public_key) = iroh::PublicKey::from_bytes(&key)
    {
      // A busy holder may put readers that prove work ahead of others.
      let work = self.node.network.work_for(public_key);
      let _ = tokio::time::timeout(PEER_TIMEOUT, work).await;
    }
    let bytes = answer.ok()?.ok()??;
    if blake3::hash(&bytes).as_bytes() != hash {
      self.misbehaved(key);
      return None;
    }
    let (content, route) = (id.content_id, peer.route());
    let transfers = &self.node.transfers;
    transfers.received(content, self.flow, key, route, bytes.len(), asked);
    Some(bytes)
  }

  /// Takes the standing of the holder `key`, which sent bytes that fail
  /// their hash, and asks it nothing more this round.
  pub(in crate::node) fn misbehaved(&self, key: [u8; 32]) {
    let holder = crate::node::hex(&key);
    tracing::warn!(holder, "A holder sent bytes that fail their hash");
    lock(&self.node.standing).misbehaved(key, crate::node::now());
    self.give_up(key);
  }
}

/// The shard indices of `group` among claims.
pub(in crate::node) fn of_group(claims: &HeldShards, group: usize) -> BTreeSet<usize> {
  let indices = u32::try_from(group).map_or(&[][..], |group| claims.of_group(group));
  indices.iter().map(|index| usize::from(*index)).collect()
}

/// How long a shard of `len` bytes may take when `at_once` of them share a
/// holder's link: [`SHARD_TIMEOUT`], and what the bytes past the first MiB
/// take at [`SLOWEST`].
fn shard_timeout(len: u64, at_once: u32) -> Duration {
  let together = len.saturating_mul(u64::from(at_once));
  let more = together.saturating_sub(BlockSize::MIN.bytes() as u64);
  SHARD_TIMEOUT + Duration::from_secs(more / SLOWEST)
}
