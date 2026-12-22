//! Connections to holders and their claims, kept for the length of one round.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::{Duration, Instant};

use kimquy_content::{BlockSize, ContentId};
use kimquy_erasure::{HeldShards, ShardId};
use kimquy_net::Peer;

use super::{PEER_TIMEOUT, SHARD_TIMEOUT};
use crate::node::Node;

/// Bytes per second below which a holder is too slow to send large shards.
const SLOWEST: u64 = 256 << 10;

/// How long a shard takes from a holder that readers queue for.
const SLOW: Duration = Duration::from_secs(2);

/// Connections opened during one round; `None` for a holder that could not
/// be reached in time.
pub(in crate::node) struct Peers<'a> {
  node: &'a Node,
  open: HashMap<[u8; 32], Option<Peer>>,
  held: HashMap<([u8; 32], ContentId), Option<HeldShards>>,
  /// Holders whose location this round already looked up.
  observed: HashSet<[u8; 32]>,
}

impl<'a> Peers<'a> {
  pub(in crate::node) fn new(node: &'a Node) -> Self {
    Self {
      node,
      open: HashMap::new(),
      held: HashMap::new(),
      observed: HashSet::new(),
    }
  }

  pub(super) async fn get(&mut self, key: [u8; 32]) -> Option<&Peer> {
    if !self.open.contains_key(&key) {
      let peer = match iroh::PublicKey::from_bytes(&key) {
        Ok(public_key) => tokio::time::timeout(PEER_TIMEOUT, self.node.network.connect(public_key))
          .await
          .ok()
          .and_then(Result::ok),
        Err(_) => None,
      };
      self.open.insert(key, peer);
    }
    self.open.get(&key).and_then(Option::as_ref)
  }

  /// Whether the holder `key` was reached this round, once it was tried.
  pub(in crate::node) fn reached(&self, key: &[u8; 32]) -> Option<bool> {
    self.open.get(key).map(Option::is_some)
  }

  /// Drops what holders said they hold, once the work on a file is done, so
  /// a round over a large catalog keeps the claims of one file at a time.
  pub(in crate::node) fn forget_claims(&mut self) {
    self.held.clear();
  }

  /// The shards of `content` the holder `key` says it holds, or `None` when
  /// it does not answer.
  pub(in crate::node) async fn held(
    &mut self,
    key: [u8; 32],
    content: ContentId,
  ) -> Option<&HeldShards> {
    if !self.held.contains_key(&(key, content)) {
      let node = self.node;
      let first = self.observed.insert(key);
      let answer = match self.get(key).await {
        Some(peer) => {
          let answer = peer.held(&content.0, PEER_TIMEOUT).await.ok();
          // After an exchange, when a direct path has had time to open.
          if first {
            node.observe(key, peer).await;
          }
          answer
        }
        None => None,
      };
      self.held.insert((key, content), answer);
    }
    self.held.get(&(key, content)).and_then(Option::as_ref)
  }

  /// Shard `id` of `len` bytes from the holder `key`, when it matches
  /// `hash`. A holder that takes longer than [`shard_timeout`] is asked
  /// nothing more this round.
  pub(in crate::node) async fn shard(
    &mut self,
    key: [u8; 32],
    id: ShardId,
    hash: &[u8; 32],
    len: u64,
  ) -> Option<Vec<u8>> {
    let most = shard_timeout(len);
    self.shard_within(key, id, hash, most, most).await
  }

  /// [`Peers::shard`] for a reader that turns elsewhere at `deadline`, if
  /// it has one, but waits at least [`PEER_TIMEOUT`].
  pub(in crate::node) async fn shard_before(
    &mut self,
    key: [u8; 32],
    id: ShardId,
    hash: &[u8; 32],
    len: u64,
    deadline: Option<Instant>,
  ) -> Option<Vec<u8>> {
    let most = shard_timeout(len);
    let patience = deadline.map_or(most, |deadline| {
      deadline
        .saturating_duration_since(Instant::now())
        .clamp(PEER_TIMEOUT, most)
    });
    self.shard_within(key, id, hash, patience, most).await
  }

  async fn shard_within(
    &mut self,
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
      self.open.insert(key, None);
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
    Some(bytes)
  }

  /// Takes the standing of the holder `key`, which sent bytes that fail
  /// their hash, and asks it nothing more this round.
  pub(in crate::node) fn misbehaved(&mut self, key: [u8; 32]) {
    crate::lock(&self.node.standing).misbehaved(key, crate::node::now());
    self.open.insert(key, None);
  }
}

/// The shard indices of `group` among claims.
pub(in crate::node) fn of_group(claims: &HeldShards, group: usize) -> BTreeSet<usize> {
  let indices = u32::try_from(group).map_or(&[][..], |group| claims.of_group(group));
  indices.iter().map(|index| usize::from(*index)).collect()
}

/// How long a shard of `len` bytes may take: [`SHARD_TIMEOUT`], and what the
/// bytes past the first MiB take at [`SLOWEST`].
fn shard_timeout(len: u64) -> Duration {
  let more = len.saturating_sub(BlockSize::MIN.bytes() as u64);
  SHARD_TIMEOUT + Duration::from_secs(more / SLOWEST)
}
