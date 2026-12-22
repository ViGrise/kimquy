//! The replication work on one group of a file.

use std::collections::BTreeSet;

use kimquy_catalog::{CatalogId, Record};
use kimquy_erasure::{LayoutRecord, ShardId, encode_group, reconstruct_group, shard_size};
use kimquy_replicate::healing::{Heal, decide, live};
use kimquy_store::Owner;

use super::holders::Holders;
use super::peers::{Peers, of_group};
use super::{Replication, store_error};
use crate::NodeError;
use crate::config::SourcePurpose;
use crate::node::pace::Pace;
use crate::node::{Node, lock};
/// The work of one replication round on one group.
pub(super) struct GroupRound<'a, 'b> {
  pub(super) node: &'a Node,
  pub(super) peers: &'b mut Peers<'a>,
  pub(super) holders: &'b Holders,
  pub(super) layout: &'b LayoutRecord,
  pub(super) record: &'b Record,
  pub(super) group: usize,
  pub(super) owner: Owner,
  pub(super) quota: u64,
  pub(super) used: &'b mut u64,
  /// The shards of the group the store held as its round began.
  pub(super) held: &'b [ShardId],
  /// `healing.enabled`: whether this node rebuilds groups.
  pub(super) healing: bool,
  /// `healing.bandwidth`, over the shards and source bytes fetched.
  pub(super) pace: &'b mut Pace,
  pub(super) report: &'b mut Replication,
}

impl GroupRound<'_, '_> {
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

  fn keep(&mut self, index: usize, bytes: &[u8]) -> Result<(), NodeError> {
    let content = self.layout.content_id();
    if self
      .node
      .store
      .layout(content)
      .map_err(store_error)?
      .is_none()
    {
      self
        .node
        .store
        .put_layout(self.layout)
        .map_err(store_error)?;
    }
    self
      .node
      .store
      .put_shard(self.owner, self.id(index), bytes)
      .map_err(store_error)?;
    *self.used += bytes.len() as u64;
    Ok(())
  }

  /// Whether each holder's claims count toward live shards: this node's own,
  /// and those of holders that passed one of its audits.
  fn counted(&self) -> Vec<bool> {
    let standing = lock(&self.node.standing);
    std::iter::once(true)
      .chain(
        self.holders.keys[1..]
          .iter()
          .map(|key| standing.proven(key)),
      )
      .collect()
  }

  /// The shard indices of the group each holder says it holds, this node's
  /// own first; `None` for a holder that did not answer.
  async fn claims(&mut self) -> Vec<Option<BTreeSet<usize>>> {
    let content = self.layout.content_id();
    let mine: BTreeSet<usize> = self.held.iter().map(|id| usize::from(id.index)).collect();
    let mut claims = vec![Some(mine)];
    for &key in &self.holders.keys[1..] {
      let answer = self.peers.held(key, content).await;
      claims.push(answer.map(|claims| of_group(claims, self.group)));
    }
    claims
  }

  pub(super) async fn run(&mut self) -> Result<(), NodeError> {
    let total = self.layout.params().total();
    let shard_len = self.shard_len()?;
    let content = self.layout.content_id();
    let placed = self.holders.place(&content, self.group, total);
    let threshold = self.holders.threshold(self.layout, self.record);
    let counted = self.counted();
    let mut claims = None;
    for (index, assigned) in placed.iter().enumerate() {
      let id = self.id(index);
      let hash = self.hash(index)?;
      match *assigned {
        Some(0) if !self.held.contains(&id) => {
          if *self.used + shard_len > self.quota {
            self.report.over_quota += 1;
            continue;
          }
          if claims.is_none() {
            claims = Some(self.claims().await);
          }
          let claimed = claims.get_or_insert_default();
          self
            .obtain(&placed, index, claimed, &counted, threshold)
            .await?;
        }
        Some(0) => {}
        Some(holder) if self.held.contains(&id) => {
          // A shard placement moved elsewhere stays until its holder proves it has it.
          if self
            .node
            .challenge(self.holders.keys[holder], id, &hash, shard_len)
            .await
          {
            self.node.store.remove_shard(id).map_err(store_error)?;
            self.report.handed_over += 1;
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
            self.node.store.remove_shard(id).map_err(store_error)?;
            self.report.handed_over += 1;
          }
        }
        _ => {}
      }
    }
    Ok(())
  }

  /// Fetches or rebuilds shard `wanted`, which placement assigns to this
  /// node. A holder that says it holds the shard and does not deliver it is
  /// taken out of `claims` for that shard, so claims alone cannot hold up
  /// the others.
  async fn obtain(
    &mut self,
    placed: &[Option<usize>],
    wanted: usize,
    claims: &mut [Option<BTreeSet<usize>>],
    counted: &[bool],
    threshold: usize,
  ) -> Result<(), NodeError> {
    if let Some(bytes) = self.node.read_shard(self.id(wanted)) {
      self.report.fetched += 1;
      return self.keep(wanted, &bytes);
    }
    let hash = self.hash(wanted)?;
    let len = self.shard_len()?;
    let mut undelivered = false;
    loop {
      match decide(placed, wanted, claims, counted, threshold) {
        Heal::Fetch(holder) => {
          let key = self.holders.keys[holder];
          if let Some(bytes) = self.peers.shard(key, self.id(wanted), &hash, len).await {
            self.pace.spend(bytes.len() as u64).await;
            self.keep(wanted, &bytes)?;
            self.report.fetched += 1;
            return Ok(());
          }
          undelivered = true;
          if let Some(Some(claimed)) = claims.get_mut(holder) {
            claimed.remove(&wanted);
          }
        }
        Heal::Rebuild if self.healing => {
          if self.rebuild(placed, wanted, claims).await? {
            self.report.rebuilt += 1;
          } else if self.rebuild_from_sources(placed, wanted, claims).await? {
            self.report.from_sources += 1;
          } else {
            self.report.missing += 1;
          }
          return Ok(());
        }
        Heal::Wait | Heal::Rebuild => {
          if undelivered {
            self.report.missing += 1;
          } else {
            self.report.waiting += 1;
          }
          return Ok(());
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

  /// Rebuilds the group from as many shards as its data shard count, taken
  /// from the holders that say they hold them, and keeps shard `wanted` and
  /// every lost shard placement assigns to a holder that answered, for that
  /// holder to fetch.
  async fn rebuild(
    &mut self,
    placed: &[Option<usize>],
    wanted: usize,
    claims: &[Option<BTreeSet<usize>>],
  ) -> Result<bool, NodeError> {
    let params = self.layout.params();
    let len = self.shard_len()?;
    let mut shards: Vec<Option<Vec<u8>>> = vec![None; params.total()];
    let mut found = 0;
    for (index, slot) in shards.iter_mut().enumerate() {
      if found == params.data() {
        break;
      }
      let id = self.id(index);
      let hash = self.hash(index)?;
      let bytes = if self.held.contains(&id) {
        self.node.store.get_shard(id).ok().flatten()
      } else {
        let mut bytes = None;
        for (holder, claim) in claims.iter().enumerate().skip(1) {
          if bytes.is_none() && claim.as_ref().is_some_and(|s| s.contains(&index)) {
            bytes = self
              .peers
              .shard(self.holders.keys[holder], id, &hash, len)
              .await;
            if let Some(bytes) = &bytes {
              self.pace.spend(bytes.len() as u64).await;
            }
          }
        }
        bytes
      };
      if bytes.is_some() {
        *slot = bytes;
        found += 1;
      }
    }
    if found < params.data() {
      return Ok(false);
    }
    let group = reconstruct_group(&shards, self.group_len()?, params)
      .map_err(|e| NodeError::Unavailable(e.to_string()))?;
    let rebuilt =
      encode_group(&group, params).map_err(|e| NodeError::Unavailable(e.to_string()))?;
    self.keep_rebuilt(&rebuilt, placed, wanted, claims)?;
    Ok(true)
  }

  /// Rebuilds the group from the external sources the file's record names,
  /// in the order the record lists them, with the sources enabled for the
  /// catalog; keeps shards as [`GroupRound::rebuild`] does.
  async fn rebuild_from_sources(
    &mut self,
    placed: &[Option<usize>],
    wanted: usize,
    claims: &[Option<BTreeSet<usize>>],
  ) -> Result<bool, NodeError> {
    let catalog = CatalogId(self.owner.0);
    match self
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
        self.pace.spend(self.group_len()?).await;
        self.keep_rebuilt(&source.shards, placed, wanted, claims)?;
        Ok(true)
      }
      Err(_) => Ok(false),
    }
  }

  /// Keeps shard `wanted` of a whole rebuilt group, and every lost shard
  /// placement assigns to a holder that answered, for that holder to fetch.
  fn keep_rebuilt(
    &mut self,
    rebuilt: &[Vec<u8>],
    placed: &[Option<usize>],
    wanted: usize,
    claims: &[Option<BTreeSet<usize>>],
  ) -> Result<(), NodeError> {
    let live = live(claims, &self.counted());
    let answered = |h: usize| claims.get(h).is_some_and(Option::is_some);
    let lost = placed.iter().enumerate().filter(|&(index, holder)| {
      index != wanted && !live.contains(&index) && holder.is_some_and(|h| h != 0 && answered(h))
    });
    let keep: Vec<usize> = std::iter::once(wanted)
      .chain(lost.map(|(index, _)| index))
      .collect();
    for index in keep {
      let bytes = &rebuilt[index];
      if blake3::hash(bytes).as_bytes() != &self.hash(index)? {
        return Err(NodeError::Unavailable(
          "a rebuilt shard does not match the layout record".into(),
        ));
      }
      if index == wanted || *self.used + bytes.len() as u64 <= self.quota {
        self.keep(index, bytes)?;
      }
    }
    Ok(())
  }
}
