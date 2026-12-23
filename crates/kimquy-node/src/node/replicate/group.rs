//! The replication work on one group of a file.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use kimquy_catalog::{CatalogId, Record};
use kimquy_erasure::{LayoutRecord, ShardId, encode_group, reconstruct_group, shard_size};
use kimquy_replicate::healing::{Heal, decide, live};
use kimquy_store::Owner;

use super::peers::of_group;
use super::{CatalogRound, Replication, store_error};
use crate::NodeError;
use crate::config::SourcePurpose;
use crate::node::{lock, now};

/// The room a catalog's quota leaves, which work side by side shares.
pub(super) struct Space {
  used: AtomicU64,
  quota: u64,
}

impl Space {
  pub(super) fn new(used: u64, quota: u64) -> Self {
    Self {
      used: AtomicU64::new(used),
      quota,
    }
  }

  /// Whether `bytes` more fit.
  pub(super) fn fits(&self, bytes: u64) -> bool {
    self.used.load(Ordering::Relaxed).saturating_add(bytes) <= self.quota
  }

  /// Takes `bytes` when they fit.
  pub(super) fn take(&self, bytes: u64) -> bool {
    let mut used = self.used.load(Ordering::Relaxed);
    loop {
      let Some(sum) = used.checked_add(bytes).filter(|sum| *sum <= self.quota) else {
        return false;
      };
      let swapped =
        self
          .used
          .compare_exchange_weak(used, sum, Ordering::Relaxed, Ordering::Relaxed);
      match swapped {
        Ok(_) => return true,
        Err(current) => used = current,
      }
    }
  }

  /// Gives back `bytes` that were taken for something not kept.
  pub(super) fn give_back(&self, bytes: u64) {
    self.used.fetch_sub(bytes, Ordering::Relaxed);
  }
}

/// Seconds for which one holder is the one to rebuild a group. Longer than
/// the default time between rounds, so every holder has a round in its turn.
const HEALER_TURN: u64 = 900;

/// The work of one replication round on one group. Several run side by side
/// on what `round` holds.
pub(super) struct GroupRound<'a> {
  pub(super) round: &'a CatalogRound<'a>,
  pub(super) layout: &'a LayoutRecord,
  pub(super) record: &'a Record,
  pub(super) group: usize,
  /// The shards of the group the store held as its round began.
  pub(super) held: &'a [ShardId],
}

impl GroupRound<'_> {
  fn id(&self, index: usize) -> ShardId {
    ShardId {
      content_id: self.layout.content_id(),
      group: self.group as u32,
      index: index as u16,
    }
  }

  fn hash(&self, index: usize) -> Result<[u8; 32], NodeError> {
    self
      .layout
      .shard_hash(self.group, index)
      .copied()
      .ok_or_else(|| NodeError::Unavailable("the layout record lacks a shard hash".into()))
  }

  /// Keeps shard `index`, whose bytes the caller took from the quota.
  /// Writing waits for the disk, on a thread that may.
  async fn keep(&self, index: usize, bytes: Vec<u8>) -> Result<(), NodeError> {
    let store = Arc::clone(&self.round.node.store);
    let (owner, id) = (self.round.owner, self.id(index));
    let known = store.shape(id.content_id).map_err(store_error)?.is_some();
    let layout = (!known).then(|| self.layout.clone());
    tokio::task::spawn_blocking(move || {
      if let Some(layout) = layout {
        store.put_layout(&layout)?;
      }
      store.put_shard(owner, id, &bytes)
    })
    .await
    .map_err(|e| NodeError::Unavailable(e.to_string()))?
    .map_err(store_error)
  }

  fn count(&self, counter: impl FnOnce(&mut Replication) -> &mut usize) {
    *counter(&mut lock(&self.round.report)) += 1;
  }

  /// Whether each holder's claims count toward live shards: this node's own,
  /// and those that [`Holders::counts`] says.
  fn counted(&self) -> Vec<bool> {
    let holders = self.round.holders;
    let standing = lock(&self.round.node.standing);
    std::iter::once(true)
      .chain((1..holders.keys.len()).map(|index| holders.counts(index, &standing)))
      .collect()
  }

  /// Drops shard `id`, unless another catalog that lists the file has it
  /// assigned to this node.
  fn drop_shard(&self, id: ShardId) -> Result<(), NodeError> {
    let node = self.round.node;
    let owners = node.store.owners_of(id.content_id).map_err(store_error)?;
    let assigned = lock(&node.assigned);
    let wanted = |owner: &Owner| {
      // A catalog that placed nothing yet may want it.
      let others = assigned.get(&CatalogId(owner.0));
      others.is_none_or(|others| others.assigns(&id))
    };
    let elsewhere = owners.iter().filter(|owner| **owner != self.round.owner);
    if elsewhere.into_iter().any(wanted) {
      return Ok(());
    }
    drop(assigned);
    node.store.remove_shard(id).map_err(store_error)?;
    self.count(|report| &mut report.handed_over);
    Ok(())
  }

  /// The shard indices of the group each holder says it holds, this node's
  /// own first; `None` for a holder that did not answer.
  async fn claims(&self) -> Vec<Option<BTreeSet<usize>>> {
    let content = self.layout.content_id();
    let mine: BTreeSet<usize> = self.held.iter().map(|id| usize::from(id.index)).collect();
    let others = self.round.holders.keys[1..].to_vec();
    let others = others.into_iter().map(|key| async move {
      let answer = self.round.peers.held(key, content).await;
      answer.map(|claims| of_group(&claims, self.group))
    });
    let mut claims = vec![Some(mine)];
    claims.extend(n0_future::join_all(others).await);
    claims
  }

  pub(super) async fn run(&self) -> Result<(), NodeError> {
    let total = self.layout.params().total();
    let shard_len = self.shard_len()?;
    let content = self.layout.content_id();
    let placed = self.round.holders.place(&content, self.group, total);
    let threshold = self.round.holders.threshold(self.layout, self.record);
    let counted = self.counted();
    let mut claims = None;
    for (index, assigned) in placed.iter().enumerate() {
      let id = self.id(index);
      let hash = self.hash(index)?;
      match *assigned {
        Some(0) if !self.held.contains(&id) => {
          if !self.round.space.take(shard_len) {
            self.count(|report| &mut report.over_quota);
            continue;
          }
          if claims.is_none() {
            claims = Some(self.claims().await);
          }
          let claimed = claims.get_or_insert_default();
          let kept = self
            .obtain(&placed, index, claimed, &counted, threshold)
            .await?;
          if !kept {
            self.round.space.give_back(shard_len);
          }
        }
        Some(0) => {}
        Some(holder) if self.held.contains(&id) => {
          // A shard placement moved elsewhere stays until its holder proves it has it.
          if self
            .round
            .node
            .challenge(self.round.holders.keys[holder], id, &hash, shard_len)
            .await
          {
            self.drop_shard(id)?;
          }
        }
        None if self.held.contains(&id) => {
          // A shard placement assigns to no holder stays while the group needs it.
          if claims.is_none() {
            claims = Some(self.claims().await);
          }
          let claimed = claims.as_deref().unwrap_or_default();
          let mut without = claimed.to_vec();
          if let Some(Some(mine)) = without.first_mut() {
            mine.remove(&index);
          }
          let others = live(&without, &counted);
          if others.len() >= threshold.min(placed.iter().flatten().count()) {
            self.drop_shard(id)?;
          }
        }
        _ => {}
      }
    }
    Ok(())
  }

  /// Fetches or rebuilds shard `wanted`, which placement assigns to this
  /// node, and returns whether the store holds it then. A holder that says it holds the shard and does not deliver it is
  /// taken out of `claims` for that shard, so claims alone cannot hold up
  /// the others.
  async fn obtain(
    &self,
    placed: &[Option<usize>],
    wanted: usize,
    claims: &mut [Option<BTreeSet<usize>>],
    counted: &[bool],
    threshold: usize,
  ) -> Result<bool, NodeError> {
    if let Some(bytes) = self.round.node.read_shard(self.id(wanted)) {
      self.count(|report| &mut report.fetched);
      self.keep(wanted, bytes).await?;
      return Ok(true);
    }
    let hash = self.hash(wanted)?;
    let len = self.shard_len()?;
    let mut undelivered = false;
    loop {
      match decide(
        placed,
        wanted,
        claims,
        counted,
        threshold,
        now() / HEALER_TURN,
      ) {
        Heal::Fetch(holder) => {
          let key = self.round.holders.keys[holder];
          if let Some(bytes) = self
            .round
            .peers
            .shard(key, self.id(wanted), &hash, len)
            .await
          {
            self.round.pace.spend(bytes.len() as u64).await;
            self.keep(wanted, bytes).await?;
            self.count(|report| &mut report.fetched);
            return Ok(true);
          }
          undelivered = true;
          if let Some(Some(claimed)) = claims.get_mut(holder) {
            claimed.remove(&wanted);
          }
        }
        Heal::Rebuild if self.round.healing => {
          // A group with its parity takes much memory, so one is rebuilt at a time.
          let _alone = self.round.rebuilding.lock().await;
          let content = self.layout.content_id();
          self.round.node.transfers.healing(content);
          if self.rebuild(placed, wanted, claims).await? {
            self.count(|report| &mut report.rebuilt);
          } else if self.rebuild_from_sources(placed, wanted, claims).await? {
            self.count(|report| &mut report.from_sources);
          } else {
            self.count(|report| &mut report.missing);
            return Ok(false);
          }
          return Ok(true);
        }
        Heal::Wait | Heal::Rebuild => {
          if undelivered {
            self.count(|report| &mut report.missing);
          } else {
            self.count(|report| &mut report.waiting);
          }
          return Ok(false);
        }
      }
    }
  }

  fn shard_len(&self) -> Result<u64, NodeError> {
    Ok(shard_size(self.group_len()?, self.layout.params()) as u64)
  }

  fn group_len(&self) -> Result<u64, NodeError> {
    self
      .layout
      .group_len(self.group)
      .ok_or_else(|| NodeError::Unavailable("the layout record lacks a group".into()))
  }

  /// Shard `index` from the store, or from the first holder in `claims` that
  /// delivers it.
  async fn any(
    &self,
    index: usize,
    claims: &[Option<BTreeSet<usize>>],
    len: u64,
  ) -> Result<Option<Vec<u8>>, NodeError> {
    let id = self.id(index);
    let hash = self.hash(index)?;
    if self.held.contains(&id) {
      return Ok(self.round.node.store.get_shard(id).ok().flatten());
    }
    for (holder, claim) in claims.iter().enumerate().skip(1) {
      if !claim.as_ref().is_some_and(|held| held.contains(&index)) {
        continue;
      }
      let key = self.round.holders.keys[holder];
      if let Some(bytes) = self.round.peers.shard(key, id, &hash, len).await {
        self.round.pace.spend(bytes.len() as u64).await;
        return Ok(Some(bytes));
      }
    }
    Ok(None)
  }

  /// Rebuilds the group from as many shards as its data shard count, taken
  /// from the holders that say they hold them, and keeps shard `wanted` and
  /// every lost shard placement assigns to a holder that answered, for that
  /// holder to fetch.
  async fn rebuild(
    &self,
    placed: &[Option<usize>],
    wanted: usize,
    claims: &[Option<BTreeSet<usize>>],
  ) -> Result<bool, NodeError> {
    let params = self.layout.params();
    let len = self.shard_len()?;
    let mut shards: Vec<Option<Vec<u8>>> = vec![None; params.total()];
    let mut found = 0;
    let mut untried = 0..params.total();
    while found < params.data() && !untried.is_empty() {
      // As many side by side as are still needed; those that fail make room
      // for the next ones.
      let next: Vec<usize> = untried.by_ref().take(params.data() - found).collect();
      let fetched = n0_future::join_all(next.into_iter().map(|index| async move {
        Ok::<_, NodeError>((index, self.any(index, claims, len).await?))
      }));
      for shard in fetched.await {
        let (index, bytes) = shard?;
        found += usize::from(bytes.is_some());
        shards[index] = bytes;
      }
    }
    if found < params.data() {
      return Ok(false);
    }
    let group = reconstruct_group(&shards, self.group_len()?, params);
    let Ok(rebuilt) = group.and_then(|group| encode_group(&group, params)) else {
      return Ok(false);
    };
    self.keep_rebuilt(rebuilt, placed, wanted, claims).await
  }

  /// Rebuilds the group from the external sources the file's record names,
  /// in the order the record lists them, with the sources enabled for the
  /// catalog; keeps shards as [`GroupRound::rebuild`] does.
  async fn rebuild_from_sources(
    &self,
    placed: &[Option<usize>],
    wanted: usize,
    claims: &[Option<BTreeSet<usize>>],
  ) -> Result<bool, NodeError> {
    let catalog = CatalogId(self.round.owner.0);
    match self
      .round
      .node
      .group_from_sources(
        catalog,
        self.record,
        self.layout,
        self.group,
        SourcePurpose::Healing,
      )
      .await
    {
      Ok(source) => {
        self.round.pace.spend(self.group_len()?).await;
        self
          .keep_rebuilt(source.shards, placed, wanted, claims)
          .await
      }
      Err(_) => Ok(false),
    }
  }

  /// Keeps shard `wanted` of a whole rebuilt group, and every lost shard
  /// placement assigns to a holder that answered, for that holder to fetch.
  /// Returns whether shard `wanted` matched the layout record, which a faulty
  /// or hostile publisher may have written wrong; the round goes on with the
  /// other files.
  async fn keep_rebuilt(
    &self,
    mut rebuilt: Vec<Vec<u8>>,
    placed: &[Option<usize>],
    wanted: usize,
    claims: &[Option<BTreeSet<usize>>],
  ) -> Result<bool, NodeError> {
    let live = live(claims, &self.counted());
    let answered = |h: usize| claims.get(h).is_some_and(Option::is_some);
    let lost = placed.iter().enumerate().filter(|&(index, holder)| {
      index != wanted && !live.contains(&index) && holder.is_some_and(|h| h != 0 && answered(h))
    });
    let keep: Vec<usize> = std::iter::once(wanted)
      .chain(lost.map(|(index, _)| index))
      .collect();
    for index in keep {
      let bytes = std::mem::take(&mut rebuilt[index]);
      if blake3::hash(&bytes).as_bytes() != &self.hash(index)? {
        if index == wanted {
          return Ok(false);
        }
        continue;
      }
      if index == wanted || self.round.space.take(bytes.len() as u64) {
        self.keep(index, bytes).await?;
      }
    }
    Ok(true)
  }
}
