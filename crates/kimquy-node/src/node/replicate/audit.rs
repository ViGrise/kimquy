//! Auditing other holders: challenges, targets and the audit round.

use kimquy_catalog::{CatalogId, MergedView, PublisherParams, Record};
use kimquy_erasure::{ShardId, shard_size};
use kimquy_net::audit::Challenge;
use kimquy_replicate::audit::{passes, pick_chunks, random};

use super::holders::Holders;
use super::peers::Peers;
use super::{Audits, PEER_TIMEOUT};
use crate::NodeError;
use crate::node::{Node, lock, now};
/// Files tried when looking for a shard placement assigns to a holder.
const AUDIT_PICKS: usize = 16;
/// Default of `audits.per_holder_per_day`.
const AUDITS_PER_HOLDER_PER_DAY: u32 = 20;
/// Holders audited at once. Each audit's timeout starts when its turn comes,
/// so a node with many holders measures them and not its own queue.
const AUDITS_AT_ONCE: usize = 4;

impl Node {
  /// Challenges holder `key` for shard `id`, whose hash is `hash`.
  pub(super) async fn challenge(
    &self,
    key: [u8; 32],
    id: ShardId,
    hash: &[u8; 32],
    shard_len: u64,
  ) -> bool {
    let (Ok(seed), Ok(nonce)) = (random::<32>(), random::<16>()) else {
      return false;
    };
    let Ok(public_key) = iroh::PublicKey::from_bytes(&key) else {
      return false;
    };
    let challenge = Challenge {
      shard: id,
      chunks: pick_chunks(shard_len, &seed),
      nonce,
    };
    match tokio::time::timeout(PEER_TIMEOUT, self.network.audit(public_key, &challenge)).await {
      Ok(Ok(Some(answer))) => passes(hash, &challenge.chunks, &answer.proofs),
      _ => false,
    }
  }

  /// One audit round for `catalog`: each other holder is audited with the
  /// probability that spreads the catalog's daily audit budget over its
  /// holders, or always when `every` is set; a holder with a recent failure
  /// is challenged again in every round until it passes or loses standing.
  pub(super) async fn audit(
    &self,
    catalog: CatalogId,
    params: &PublisherParams,
    view: &MergedView<Record>,
    holders: &Holders,
    every: bool,
  ) -> Result<Audits, NodeError> {
    let mut report = Audits::default();
    let elapsed = {
      let mut last = lock(&self.audited);
      let now = now();
      let previous = last.insert(catalog, now).unwrap_or(now);
      now.saturating_sub(previous)
    };
    let per_day = params
      .audits_per_holder_per_day
      .unwrap_or(AUDITS_PER_HOLDER_PER_DAY);
    let giving: Vec<[u8; 32]> = (1..holders.keys.len())
      .filter(|&index| holders.gives_space(index))
      .map(|index| holders.keys[index])
      .collect();
    let auditors = giving.len().max(1);
    let chance = f64::from(per_day) * elapsed as f64 / 86_400.0 / auditors as f64;
    let mut records = Vec::new();
    for (_, visible) in view.iter() {
      if self.config().allows(catalog, &visible.entry.license)? {
        records.push(&visible.entry);
      }
    }
    let chosen: Vec<[u8; 32]> = giving
      .into_iter()
      .filter(|key| {
        let standing = lock(&self.standing);
        every || standing.pending(key) || !standing.proven(key) || roll() < chance
      })
      .collect();
    let records = &records;
    let turns = &tokio::sync::Semaphore::new(AUDITS_AT_ONCE);
    let results: Vec<([u8; 32], bool)> =
      n0_future::join_all(chosen.into_iter().map(|key| async move {
        let _turn = turns.acquire().await.ok()?;
        let passed = match self.audit_holder(key, records).await {
          Target::Shard(id, hash, len) => Some(self.challenge(key, id, &hash, len).await),
          Target::Unreachable => Some(false),
          Target::Nothing => None,
        };
        passed.map(|passed| (key, passed))
      }))
      .await
      .into_iter()
      .flatten()
      .collect();
    let mut standing = lock(&self.standing);
    for (key, passed) in results {
      let counted = standing.counts(&key, now());
      standing.record(key, passed, now());
      if passed {
        report.passed += 1;
      } else {
        report.failed += 1;
        if counted && !standing.counts(&key, now()) {
          report.lost += 1;
        }
      }
    }
    Ok(report)
  }

  /// A shard to challenge `key` for: one it says it holds, from files
  /// picked at random among those whose layout this node knows.
  async fn audit_holder(&self, key: [u8; 32], records: &[&Record]) -> Target {
    let mut peers = Peers::new(self);
    if peers.get(key).await.is_none() {
      // A holder this node may not call has failed nothing. It stays in
      // placement, so this node places shards as the others do.
      return if self.may_call(&key).await {
        Target::Unreachable
      } else {
        Target::Nothing
      };
    }
    for _ in 0..AUDIT_PICKS.min(records.len() * 2) {
      let record = records[pick(records.len())];
      let layout = match self.store.layout(record.content_id) {
        Ok(Some(layout)) => Some(layout),
        _ => lock(&self.layouts).get(&record.layout_id).cloned(),
      };
      let Some(layout) = layout else {
        continue;
      };
      let Some(claims) = peers.held(key, record.content_id).await else {
        return Target::Unreachable;
      };
      if claims.is_empty() {
        continue;
      }
      let (group, mut index) = claims[pick(claims.len())];
      let params = layout.params();
      if claims.iter().filter(|(g, _)| *g == group).count() >= params.total() {
        // A holder of the whole group computes parity shards from its data
        // shards, so a data shard proves as much at a fraction of the work.
        index = pick(params.data()) as u16;
      }
      let (Some(hash), Some(group_len)) = (
        layout.shard_hash(group as usize, usize::from(index)),
        layout.group_len(group as usize),
      ) else {
        // A claim the layout does not have is a false claim.
        return Target::Shard(
          ShardId {
            content_id: record.content_id,
            group,
            index,
          },
          [0; 32],
          0,
        );
      };
      return Target::Shard(
        ShardId {
          content_id: record.content_id,
          group,
          index,
        },
        *hash,
        shard_size(group_len, params) as u64,
      );
    }
    Target::Nothing
  }
}

/// What an audit of one holder challenges.
enum Target {
  /// A shard the holder says it holds: its ID, hash and length.
  Shard(ShardId, [u8; 32], u64),
  /// The holder did not answer.
  Unreachable,
  /// The holder holds nothing of the files picked.
  Nothing,
}

/// A uniform draw in `[0, 1)` from the operating system's randomness.
fn roll() -> f64 {
  random::<8>().map_or(1.0, |b| {
    (u64::from_le_bytes(b) >> 11) as f64 / (1u64 << 53) as f64
  })
}

/// A uniform index below `n`, for `n > 0`.
fn pick(n: usize) -> usize {
  random::<8>().map_or(0, |b| (u64::from_le_bytes(b) % n.max(1) as u64) as usize)
}
