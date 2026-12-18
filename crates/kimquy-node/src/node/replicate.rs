//! Replication on a node: holding the shards placement assigns it,
//! rebuilding shards no holder has, handing over shards placement moved,
//! and auditing the other holders (`docs/design.md`, section 5).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use kimquy_catalog::{CatalogId, MergedView, PublisherParams, Record};
use kimquy_content::ContentId;
use kimquy_erasure::{LayoutRecord, ShardId, encode_group, reconstruct_group, shard_size};
use kimquy_net::Peer;
use kimquy_net::audit::Challenge;
use kimquy_net::dht::NodeId;
use kimquy_replicate::audit::{passes, pick_chunks, random};
use kimquy_replicate::placement::{Holder, Limits, place_group};
use kimquy_store::{Owner, StoreError};

use super::{Node, lock, now};
use crate::NodeError;

/// How long a holder may take to connect, send a shard or answer an audit.
/// It allows for one relay hop.
const PEER_TIMEOUT: Duration = Duration::from_secs(5);
/// Files tried when looking for a shard placement assigns to a holder.
const AUDIT_PICKS: usize = 16;
/// Default of `audits.per_holder_per_day`.
const AUDITS_PER_HOLDER_PER_DAY: u32 = 20;

/// What one replication round did for a catalog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Replication {
  /// Shards fetched from another holder.
  pub fetched: usize,
  /// Shards rebuilt from other shards of their group.
  pub rebuilt: usize,
  /// Shards dropped after the holder placement assigns them proved it has them.
  pub handed_over: usize,
  /// Files released because the catalog no longer lists them.
  pub released: usize,
  /// Assigned shards that could be neither fetched nor rebuilt.
  pub missing: usize,
  /// Assigned shards left out because the catalog's quota is used up.
  pub over_quota: usize,
}

/// What one audit round found for a catalog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Audits {
  /// Holders whose audit passed.
  pub passed: usize,
  /// Holders whose audit failed.
  pub failed: usize,
  /// Holders that lost standing in this round.
  pub lost: usize,
}

fn store_error(e: StoreError) -> NodeError {
  NodeError::Unavailable(e.to_string())
}

/// The holders placement uses for a catalog: this node first, then every
/// holder with a current record whose shards this node counts.
struct Holders {
  keys: Vec<[u8; 32]>,
  placement: Vec<Holder>,
  /// Holders with a current record that lost standing with this node.
  lost: Vec<Holder>,
  limits: Limits,
}

impl Holders {
  fn place_on(
    &self,
    holders: &[Holder],
    content: &ContentId,
    group: usize,
    shards: usize,
  ) -> Vec<Option<usize>> {
    place_group(
      holders,
      &content.0,
      group as u32,
      shards as u16,
      self.limits,
    )
  }

  fn place(&self, content: &ContentId, group: usize, shards: usize) -> Vec<Option<usize>> {
    self.place_on(&self.placement, content, group, shards)
  }

  /// The holder placement assigned shard `index` before holders lost
  /// standing, when it still counts: the most likely place of a shard
  /// that is moving.
  fn earlier(
    &self,
    content: &ContentId,
    group: usize,
    index: usize,
    shards: usize,
  ) -> Option<usize> {
    let everyone = [self.placement.as_slice(), self.lost.as_slice()].concat();
    self
      .place_on(&everyone, content, group, shards)
      .get(index)
      .copied()
      .flatten()
      .filter(|&i| i < self.keys.len())
  }

  /// Holders to ask for shard `index` in turn: the one placement would pick
  /// without this node and the one it picked before holders lost standing
  /// first, since they most likely hold it, then every other holder.
  fn sources(&self, content: &ContentId, group: usize, index: usize, shards: usize) -> Vec<usize> {
    let without_me = self.place_on(&self.placement[1..], content, group, shards);
    let likely = [
      without_me.get(index).copied().flatten().map(|i| i + 1),
      self.earlier(content, group, index, shards),
    ];
    let mut order: Vec<usize> = likely.into_iter().flatten().filter(|&i| i != 0).collect();
    order.dedup();
    let rest: Vec<usize> = (1..self.keys.len())
      .filter(|i| !order.contains(i))
      .collect();
    order.extend(rest);
    order
  }
}

/// Connections opened during one round; `None` for a holder that could not
/// be reached in time.
struct Peers<'a> {
  node: &'a Node,
  open: HashMap<[u8; 32], Option<Peer>>,
}

impl<'a> Peers<'a> {
  fn new(node: &'a Node) -> Self {
    Self {
      node,
      open: HashMap::new(),
    }
  }

  async fn get(&mut self, key: [u8; 32]) -> Option<&Peer> {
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

  /// Shard `id` from the holder `key`, when it matches `hash`.
  async fn shard(&mut self, key: [u8; 32], id: ShardId, hash: &[u8; 32]) -> Option<Vec<u8>> {
    let peer = self.get(key).await?;
    let bytes = tokio::time::timeout(PEER_TIMEOUT, peer.shard(id))
      .await
      .ok()?
      .ok()??;
    (blake3::hash(&bytes).as_bytes() == hash).then_some(bytes)
  }
}

impl Node {
  /// The holders of `catalog` this node places shards on.
  async fn holders(&self, catalog: CatalogId, quota: u64, params: &PublisherParams) -> Holders {
    let me = self.network.public_key();
    let mut keys = vec![me];
    let mut placement = vec![Holder {
      node: NodeId::of(&me).0,
      capacity: quota,
      country: None,
      network: None,
    }];
    let mut lost = Vec::new();
    let records = self.network.dht().holders(catalog.0).await;
    let mut standing = lock(&self.standing);
    for record in records {
      if record.public_key == me {
        continue;
      }
      let holder = Holder {
        node: NodeId::of(&record.public_key).0,
        capacity: record.capacity,
        country: record.country,
        network: record.network,
      };
      if standing.counts(&record.public_key, now()) {
        keys.push(record.public_key);
        placement.push(holder);
      } else {
        lost.push(holder);
      }
    }
    let limits = Limits::default();
    Holders {
      keys,
      placement,
      lost,
      limits: Limits {
        max_share_per_country: params
          .max_share_per_country
          .unwrap_or(limits.max_share_per_country),
        max_share_per_network: params
          .max_share_per_network
          .unwrap_or(limits.max_share_per_network),
      },
    }
  }

  /// Bytes of shards the store keeps for `owner`.
  fn used(&self, owner: Owner) -> Result<u64, NodeError> {
    let mut used = 0;
    for content in self.store.owned_by(owner).map_err(store_error)? {
      if self
        .store
        .whole_file_path(content)
        .map_err(store_error)?
        .is_some()
      {
        continue;
      }
      let Some(layout) = self.store.layout(content).map_err(store_error)? else {
        continue;
      };
      for id in self.store.shards_of(content).map_err(store_error)? {
        let group_len = layout.group_len(id.group as usize).unwrap_or(0);
        used += shard_size(group_len, layout.params()) as u64;
      }
    }
    Ok(used)
  }

  /// The layout record of `record`'s file: from the store, the round's
  /// cache, or a holder, checked against the record.
  async fn layout(
    &self,
    peers: &mut Peers<'_>,
    holders: &Holders,
    record: &Record,
  ) -> Result<Option<Arc<LayoutRecord>>, NodeError> {
    if let Some(layout) = self.store.layout(record.content_id).map_err(store_error)? {
      return Ok(Some(layout));
    }
    if let Some(layout) = lock(&self.layouts).get(&record.layout_id) {
      return Ok(Some(Arc::clone(layout)));
    }
    for &key in &holders.keys[1..] {
      let Some(peer) = peers.get(key).await else {
        continue;
      };
      let fetched = tokio::time::timeout(PEER_TIMEOUT, peer.object(&record.layout_id.0)).await;
      let Ok(Ok(Some(bytes))) = fetched else {
        continue;
      };
      let Ok(layout) = LayoutRecord::decode(&bytes) else {
        continue;
      };
      if layout.content_id() == record.content_id && layout.id().ok() == Some(record.layout_id) {
        let layout = Arc::new(layout);
        lock(&self.layouts).insert(record.layout_id, Arc::clone(&layout));
        return Ok(Some(layout));
      }
    }
    Ok(None)
  }

  /// One replication round for `catalog` with `quota` bytes: releases files
  /// the catalog no longer lists (design rule 4), then, for every file with
  /// a license that replicates by default (design rule 3), fetches or
  /// rebuilds the shards placement assigns this node and hands over the
  /// ones it assigns elsewhere.
  async fn replicate(
    &self,
    catalog: CatalogId,
    quota: u64,
    view: &MergedView<Record>,
    holders: &Holders,
  ) -> Result<Replication, NodeError> {
    let mut report = Replication::default();
    let owner = Owner(catalog.0);
    for content in self.store.owned_by(owner).map_err(store_error)? {
      if view.get(&content.0).is_none() {
        self.store.release(owner, content).map_err(store_error)?;
        report.released += 1;
      }
    }
    let mut peers = Peers::new(self);
    let mut used = self.used(owner)?;
    for (_, visible) in view.iter() {
      let record = &visible.entry;
      let content = record.content_id;
      let whole = self
        .store
        .whole_file_path(content)
        .map_err(store_error)?
        .is_some();
      if whole || !record.license.auto_replicates_by_default() {
        continue;
      }
      let Some(layout) = self.layout(&mut peers, holders, record).await? else {
        report.missing += 1;
        continue;
      };
      let held: HashSet<ShardId> = self
        .store
        .shards_of(content)
        .map_err(store_error)?
        .into_iter()
        .collect();
      for group in 0..layout.group_count() {
        let mut round = GroupRound {
          node: self,
          peers: &mut peers,
          holders,
          layout: &layout,
          group,
          owner,
          quota,
          used: &mut used,
          held: &held,
          report: &mut report,
        };
        round.run().await?;
      }
    }
    Ok(report)
  }

  /// One round of replication and audits for `catalog` with `quota` bytes,
  /// from one view of its holders. Replication runs when `replicate` is
  /// set; audits reach every holder when `every` is set.
  pub(crate) async fn maintain(
    &self,
    catalog: CatalogId,
    quota: u64,
    replicate: bool,
    every: bool,
  ) -> Result<(Replication, Audits), NodeError> {
    let Some((verified, view)) = self.catalogs.view::<Record>(&catalog)? else {
      return Ok(Default::default());
    };
    let params = &verified.header.defaults;
    let holders = self.holders(catalog, quota, params).await;
    let replication = if replicate {
      self.replicate(catalog, quota, &view, &holders).await?
    } else {
      Replication::default()
    };
    let audits = self.audit(catalog, params, &view, &holders, every).await?;
    Ok((replication, audits))
  }

  /// Challenges holder `key` for shard `id`, whose hash is `hash`.
  async fn challenge(&self, key: [u8; 32], id: ShardId, hash: &[u8; 32], shard_len: u64) -> bool {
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
  async fn audit(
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
    let auditors = holders.keys.len().saturating_sub(1).max(1);
    let chance = f64::from(per_day) * elapsed as f64 / 86_400.0 / auditors as f64;
    let records: Vec<&Record> = view
      .iter()
      .map(|(_, v)| &v.entry)
      .filter(|r| r.license.auto_replicates_by_default())
      .collect();
    let mut peers = Peers::new(self);
    let mut targets = Vec::new();
    for holder in 1..holders.keys.len() {
      let key = holders.keys[holder];
      let pending = lock(&self.standing).pending(&key);
      if !(every || pending || roll() < chance) {
        continue;
      }
      if let Some(target) = self
        .pick_shard(&mut peers, holders, &records, holder)
        .await?
      {
        targets.push((key, target));
      }
    }
    let results = n0_future::join_all(targets.iter().map(|(key, (id, hash, len))| async move {
      (*key, self.challenge(*key, *id, hash, *len).await)
    }))
    .await;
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

  /// A shard placement assigns to holder `holder`, from files picked at random.
  async fn pick_shard(
    &self,
    peers: &mut Peers<'_>,
    holders: &Holders,
    records: &[&Record],
    holder: usize,
  ) -> Result<Option<(ShardId, [u8; 32], u64)>, NodeError> {
    if records.is_empty() {
      return Ok(None);
    }
    for _ in 0..AUDIT_PICKS {
      let record = records[pick(records.len())];
      let Some(layout) = self.layout(peers, holders, record).await? else {
        continue;
      };
      let group = pick(layout.group_count());
      let total = layout.params().total();
      let placed = holders.place(&record.content_id, group, total);
      let Some(index) = placed.iter().position(|&h| h == Some(holder)) else {
        continue;
      };
      let (Some(hash), Some(group_len)) =
        (layout.shard_hash(group, index), layout.group_len(group))
      else {
        continue;
      };
      let id = ShardId {
        content_id: record.content_id,
        group: group as u32,
        index: index as u16,
      };
      return Ok(Some((
        id,
        *hash,
        shard_size(group_len, layout.params()) as u64,
      )));
    }
    Ok(None)
  }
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

/// The work of one replication round on one group.
struct GroupRound<'a, 'b> {
  node: &'a Node,
  peers: &'b mut Peers<'a>,
  holders: &'b Holders,
  layout: &'b LayoutRecord,
  group: usize,
  owner: Owner,
  quota: u64,
  used: &'b mut u64,
  held: &'b HashSet<ShardId>,
  report: &'b mut Replication,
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

  async fn run(&mut self) -> Result<(), NodeError> {
    let total = self.layout.params().total();
    let group_len = self
      .layout
      .group_len(self.group)
      .ok_or_else(|| NodeError::Unavailable("the layout record lacks a group".into()))?;
    let shard_len = shard_size(group_len, self.layout.params()) as u64;
    let content = self.layout.content_id();
    let placed = self.holders.place(&content, self.group, total);
    for (index, assigned) in placed.iter().enumerate() {
      let id = self.id(index);
      let hash = self.hash(index)?;
      match *assigned {
        Some(0) if !self.held.contains(&id) => {
          if *self.used + shard_len > self.quota {
            self.report.over_quota += 1;
            continue;
          }
          let mut fetched = None;
          for holder in self.holders.sources(&content, self.group, index, total) {
            fetched = self.peers.shard(self.holders.keys[holder], id, &hash).await;
            if fetched.is_some() {
              break;
            }
          }
          match fetched {
            Some(bytes) => {
              self.keep(index, &bytes)?;
              self.report.fetched += 1;
            }
            None if self.rebuild(&placed, index, group_len).await? => self.report.rebuilt += 1,
            None => self.report.missing += 1,
          }
        }
        Some(0) => {}
        _ if self.held.contains(&id) => {
          // Shards placement assigns elsewhere stay until their holder proves it has them.
          let handed = match *assigned {
            None => true,
            Some(holder) => {
              self
                .node
                .challenge(self.holders.keys[holder], id, &hash, shard_len)
                .await
            }
          };
          if handed {
            self.node.store.remove_shard(id).map_err(store_error)?;
            self.report.handed_over += 1;
          }
        }
        _ => {}
      }
    }
    Ok(())
  }

  /// Rebuilds the group from as many shards as its data shard count and
  /// keeps shard `wanted`, and every other shard whose assigned holder did
  /// not have it, so that holder can fetch it from here.
  async fn rebuild(
    &mut self,
    placed: &[Option<usize>],
    wanted: usize,
    group_len: u64,
  ) -> Result<bool, NodeError> {
    let params = self.layout.params();
    let mut shards: Vec<Option<Vec<u8>>> = vec![None; params.total()];
    let mut lacking = Vec::new();
    let mut found = 0;
    for (index, assigned) in placed.iter().enumerate() {
      if found == params.data() {
        break;
      }
      let id = self.id(index);
      let hash = self.hash(index)?;
      let content = self.layout.content_id();
      let total = params.total();
      let mut bytes = None;
      if self.held.contains(&id) {
        bytes = self.node.store.get_shard(id).ok().flatten();
      } else {
        let earlier = self.holders.earlier(&content, self.group, index, total);
        for holder in [*assigned, earlier].into_iter().flatten() {
          if holder != 0 && bytes.is_none() {
            bytes = self.peers.shard(self.holders.keys[holder], id, &hash).await;
          }
        }
        if bytes.is_none() && assigned.is_some_and(|h| h != 0) {
          lacking.push(index);
        }
      }
      if let Some(bytes) = bytes {
        shards[index] = Some(bytes);
        found += 1;
      }
    }
    if found < params.data() {
      return Ok(false);
    }
    let group = reconstruct_group(&shards, group_len, params)
      .map_err(|e| NodeError::Unavailable(e.to_string()))?;
    let rebuilt =
      encode_group(&group, params).map_err(|e| NodeError::Unavailable(e.to_string()))?;
    for index in std::iter::once(wanted).chain(lacking) {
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
    Ok(true)
  }
}
