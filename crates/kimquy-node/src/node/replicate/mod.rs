//! Replication on a node: holding the shards placement assigns it,
//! rebuilding shards no holder has, handing over shards placement moved,
//! and auditing the other holders (`docs/replication.md`).

mod audit;
mod group;
mod holders;
mod peers;

pub(in crate::node) use holders::Holders;
pub(in crate::node) use peers::Peers;

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use kimquy_catalog::{CatalogId, MergedView, Record};
use kimquy_erasure::{LayoutRecord, ShardId, shard_size};
use kimquy_store::{Owner, StoreError};

use crate::node::pace::Pace;
use crate::node::{Node, lock};
use crate::{NodeError, Scope};
use group::GroupRound;

/// How long a holder may take to connect, say what it holds or answer an
/// audit.
/// It allows for one relay hop.
const PEER_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a holder may take to send a shard. One that keeps the whole file
/// may have to compress and encode the shard's group first.
const SHARD_TIMEOUT: Duration = Duration::from_secs(30);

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
  /// Files kept whole because the catalog is pinned (`storage.pin = "full"`).
  pub pinned: usize,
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

impl Node {
  /// Reads `record`'s file from the network and keeps it whole for `owner`;
  /// the whole file replaces the shards of it the store held.
  async fn pin(
    &self,
    owner: Owner,
    record: &Record,
    layout: &LayoutRecord,
  ) -> Result<(), NodeError> {
    let scratch = self.folder.join("tmp");
    fs::create_dir_all(&scratch)?;
    let file = scratch.join(format!("pin-{}", record.content_id));
    let _ = fs::remove_file(&file);
    let result = async {
      self.read_file(record.content_id, &file, false).await?;
      self.store.put_layout(layout).map_err(store_error)?;
      self
        .store
        .pin_whole_file(owner, record.content_id, &file, Path::new(&record.path))
        .map_err(store_error)?;
      Ok(())
    }
    .await;
    let _ = fs::remove_file(&file);
    result
  }

  /// Bytes the store keeps for `owner`: shards, and whole files at their
  /// original length when `counts_whole` is set.
  pub(super) fn used(&self, owner: Owner, counts_whole: bool) -> Result<u64, NodeError> {
    let mut used = 0;
    for content in self.store.owned_by(owner).map_err(store_error)? {
      let Some(layout) = self.store.layout(content).map_err(store_error)? else {
        continue;
      };
      if self
        .store
        .whole_file_path(content)
        .map_err(store_error)?
        .is_some()
      {
        if counts_whole {
          used += layout.original_len();
        }
        continue;
      }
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
      let bytes = match fetched {
        Ok(Ok(Some(bytes))) => bytes,
        Ok(Err(kimquy_net::NetError::HashMismatch)) => {
          peers.misbehaved(key);
          continue;
        }
        _ => continue,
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
  /// the catalog no longer lists (runtime invariant 4), then, for every file with
  /// a license `licenses.allow` accepts (runtime invariant 3), fetches or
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
    let mut unlisted = false;
    for content in self.store.owned_by(owner).map_err(store_error)? {
      if self.blocklist.contains(&content) {
        self.store.release(owner, content).map_err(store_error)?;
        report.released += 1;
      } else if view.get(&content.0).is_none() {
        unlisted = true;
      }
    }
    if unlisted {
      // `view` may be older than a file published since.
      let publisher = self.publisher.clone();
      report.released += tokio::task::spawn_blocking(move || publisher.release_unlisted(catalog))
        .await
        .map_err(|e| NodeError::Unavailable(e.to_string()))??;
    }
    let mut peers = Peers::new(self);
    let counts_whole = !self.published()?.contains(&catalog)
      || self.config().enabled("storage.count_published", catalog)?;
    let mut used = self.used(owner, counts_whole)?;
    let mut pace = Pace::new(self.config().healing_bandwidth(catalog)?);
    for (_, visible) in view.iter() {
      let record = &visible.entry;
      let content = record.content_id;
      let whole = self
        .store
        .whole_file_path(content)
        .map_err(store_error)?
        .is_some();
      if whole
        || !self.config().allows(catalog, &record.license)?
        || self.blocklist.contains(&content)
      {
        continue;
      }
      let Some(layout) = self.layout(&mut peers, holders, record).await? else {
        report.missing += 1;
        continue;
      };
      if self
        .config()
        .pins_whole_files(Scope::File(Some(catalog), content))?
      {
        if used + layout.original_len() > quota {
          report.over_quota += 1;
        } else if self.pin(owner, record, &layout).await.is_ok() {
          used += layout.original_len();
          report.pinned += 1;
        } else {
          report.missing += 1;
        }
        continue;
      }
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
          healing: self.config().enabled("healing.enabled", catalog)?,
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
    let space = self.space(catalog)?;
    let holders = self.holders(catalog, space, params).await;
    if space > 0 {
      lock(&self.rated).insert(catalog, holders.keys[1..].to_vec());
    }
    let replication = if replicate {
      self.replicate(catalog, quota, &view, &holders).await?
    } else {
      Replication::default()
    };
    let audits = if self.config().enabled("audits.enabled", catalog)? {
      self.audit(catalog, params, &view, &holders, every).await?
    } else {
      Audits::default()
    };
    Ok((replication, audits))
  }
}
