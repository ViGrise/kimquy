//! Replication on a node: holding the shards placement assigns it,
//! rebuilding shards no holder has, handing over shards placement moved,
//! and auditing the other holders (`docs/design.md`, section 5).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use kimquy_catalog::{CatalogId, MergedView, PublisherParams, Record};
use kimquy_content::ContentId;
use kimquy_erasure::{LayoutRecord, ShardId, encode_group, reconstruct_group, shard_size};
use kimquy_net::Peer;
use kimquy_net::audit::Challenge;
use kimquy_net::dht::NodeId;
use kimquy_replicate::audit::{passes, pick_chunks, random};
use kimquy_replicate::healing::{Heal, decide, default_threshold, live};
use kimquy_replicate::placement::{Holder, Limits, place_group};
use kimquy_store::{Owner, StoreError};

use super::pace::Pace;
use super::{Node, lock, now};
use crate::NodeError;
use crate::config::SourcePurpose;
use crate::locate::Location;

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
  /// Assigned shards rebuilt from an external source, because too few
  /// shards of their group were left on holders.
  pub from_sources: usize,
  /// Assigned shards left for later: the group has enough live shards, or
  /// another holder rebuilds it.
  pub waiting: usize,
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
pub(super) struct Holders {
  pub(super) keys: Vec<[u8; 32]>,
  placement: Vec<Holder>,
  limits: Limits,
  /// `healing.threshold`, when the catalog sets it.
  threshold: Option<u16>,
}

impl Holders {
  /// The placement entry of holder `index`: its capacity and the country
  /// and network it counts under.
  pub(super) fn entry(&self, index: usize) -> Option<&Holder> {
    self.placement.get(index)
  }

  pub(super) fn place(
    &self,
    content: &ContentId,
    group: usize,
    shards: usize,
  ) -> Vec<Option<usize>> {
    place_group(
      &self.placement,
      &content.0,
      group as u32,
      shards as u16,
      self.limits,
    )
  }

  pub(super) fn threshold(&self, layout: &LayoutRecord) -> usize {
    let params = layout.params();
    self.threshold.map_or_else(
      || default_threshold(params.data(), params.total()),
      usize::from,
    )
  }
}

/// The `(group, index)` of the shards of a file a holder says it holds.
type Claims = Vec<(u32, u16)>;

/// Connections opened during one round; `None` for a holder that could not
/// be reached in time.
pub(super) struct Peers<'a> {
  node: &'a Node,
  open: HashMap<[u8; 32], Option<Peer>>,
  held: HashMap<([u8; 32], ContentId), Option<Claims>>,
  /// Holders whose location this round already looked up.
  observed: HashSet<[u8; 32]>,
}

impl<'a> Peers<'a> {
  pub(super) fn new(node: &'a Node) -> Self {
    Self {
      node,
      open: HashMap::new(),
      held: HashMap::new(),
      observed: HashSet::new(),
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

  /// Whether the holder `key` was reached this round, once it was tried.
  pub(super) fn reached(&self, key: &[u8; 32]) -> Option<bool> {
    self.open.get(key).map(Option::is_some)
  }

  /// The shards of `content` the holder `key` says it holds, or `None` when
  /// it does not answer.
  pub(super) async fn held(&mut self, key: [u8; 32], content: ContentId) -> Option<&[(u32, u16)]> {
    if !self.held.contains_key(&(key, content)) {
      let node = self.node;
      let first = self.observed.insert(key);
      let answer = match self.get(key).await {
        Some(peer) => {
          let answer = tokio::time::timeout(PEER_TIMEOUT, peer.held(&content.0))
            .await
            .ok()
            .and_then(Result::ok);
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
    self.held.get(&(key, content)).and_then(Option::as_deref)
  }

  /// Shard `id` from the holder `key`, when it matches `hash`.
  pub(super) async fn shard(
    &mut self,
    key: [u8; 32],
    id: ShardId,
    hash: &[u8; 32],
  ) -> Option<Vec<u8>> {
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
  pub(super) async fn holders(
    &self,
    catalog: CatalogId,
    quota: u64,
    params: &PublisherParams,
  ) -> Holders {
    let me = self.network.public_key();
    let mut keys = vec![me];
    let own = self.own_location().await;
    let mut placement = vec![Holder {
      node: NodeId::of(&me).0,
      capacity: quota,
      country: own.country,
      network: own.network,
    }];
    let records = self.network.dht().holders(catalog.0).await;
    let mut standing = lock(&self.standing);
    for record in records {
      if record.public_key == me {
        continue;
      }
      let declared = Location {
        country: record.country,
        network: record.network,
      };
      let location = Location::checked(declared, self.seen(&record.public_key).as_ref());
      let holder = Holder {
        node: NodeId::of(&record.public_key).0,
        capacity: record.capacity,
        country: location.country,
        network: location.network,
      };
      if standing.counts(&record.public_key, now()) {
        keys.push(record.public_key);
        placement.push(holder);
      }
    }
    let limits = Limits::default();
    Holders {
      keys,
      placement,
      threshold: params.healing_threshold,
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
  pub(super) async fn layout(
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
  /// a license `licenses.allow` accepts (design rule 3), fetches or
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
    let mut pace = Pace::new(self.config.healing_bandwidth(catalog)?);
    for (_, visible) in view.iter() {
      let record = &visible.entry;
      let content = record.content_id;
      let whole = self
        .store
        .whole_file_path(content)
        .map_err(store_error)?
        .is_some();
      if whole || !self.config.allows(catalog, &record.license)? {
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
          record,
          group,
          owner,
          quota,
          used: &mut used,
          held: &held,
          healing: self.config.enabled("healing.enabled", catalog)?,
          pace: &mut pace,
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
    let audits = if self.config.enabled("audits.enabled", catalog)? {
      self.audit(catalog, params, &view, &holders, every).await?
    } else {
      Audits::default()
    };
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
    let mut records = Vec::new();
    for (_, visible) in view.iter() {
      if self.config.allows(catalog, &visible.entry.license)? {
        records.push(&visible.entry);
      }
    }
    let chosen: Vec<[u8; 32]> = holders.keys[1..]
      .iter()
      .copied()
      .filter(|key| {
        let standing = lock(&self.standing);
        every || standing.pending(key) || !standing.proven(key) || roll() < chance
      })
      .collect();
    let records = &records;
    let results: Vec<([u8; 32], bool)> =
      n0_future::join_all(chosen.into_iter().map(|key| async move {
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
      return Target::Unreachable;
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
      let (group, index) = claims[pick(claims.len())];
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
        shard_size(group_len, layout.params()) as u64,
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

/// The work of one replication round on one group.
struct GroupRound<'a, 'b> {
  node: &'a Node,
  peers: &'b mut Peers<'a>,
  holders: &'b Holders,
  layout: &'b LayoutRecord,
  record: &'b Record,
  group: usize,
  owner: Owner,
  quota: u64,
  used: &'b mut u64,
  held: &'b HashSet<ShardId>,
  /// `healing.enabled`: whether this node rebuilds groups.
  healing: bool,
  /// `healing.bandwidth`, over the shards and source bytes fetched.
  pace: &'b mut Pace,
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

  /// The shard indices of the group each holder says it holds, this node's
  /// own first; `None` for a holder that did not answer.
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

  async fn claims(&mut self) -> Vec<Option<BTreeSet<usize>>> {
    let content = self.layout.content_id();
    let group = self.group as u32;
    let mine: BTreeSet<usize> = self
      .held
      .iter()
      .filter(|id| id.group == group)
      .map(|id| usize::from(id.index))
      .collect();
    let mut claims = vec![Some(mine)];
    for &key in &self.holders.keys[1..] {
      let answer = self.peers.held(key, content).await.map(|pairs| {
        pairs
          .iter()
          .filter(|&&(g, _)| g == group)
          .map(|&(_, index)| usize::from(index))
          .collect()
      });
      claims.push(answer);
    }
    claims
  }

  async fn run(&mut self) -> Result<(), NodeError> {
    let total = self.layout.params().total();
    let shard_len = shard_size(self.group_len()?, self.layout.params()) as u64;
    let content = self.layout.content_id();
    let placed = self.holders.place(&content, self.group, total);
    let threshold = self.holders.threshold(self.layout);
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
          let claimed = claims.as_deref().unwrap_or_default();
          match decide(&placed, index, claimed, &counted, threshold) {
            Heal::Fetch(holder) => {
              match self.peers.shard(self.holders.keys[holder], id, &hash).await {
                Some(bytes) => {
                  self.pace.spend(bytes.len() as u64).await;
                  self.keep(index, &bytes)?;
                  self.report.fetched += 1;
                }
                None => self.report.missing += 1,
              }
            }
            Heal::Wait => self.report.waiting += 1,
            Heal::Rebuild if !self.healing => self.report.waiting += 1,
            Heal::Rebuild => {
              if self.rebuild(&placed, index, claimed).await? {
                self.report.rebuilt += 1;
              } else if self.rebuild_from_sources(&placed, index, claimed).await? {
                self.report.from_sources += 1;
              } else {
                self.report.missing += 1;
              }
            }
          }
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
            bytes = self.peers.shard(self.holders.keys[holder], id, &hash).await;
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
      Ok(shards) => {
        self.pace.spend(self.group_len()?).await;
        self.keep_rebuilt(&shards, placed, wanted, claims)?;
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
