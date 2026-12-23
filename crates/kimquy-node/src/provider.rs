//! What a node serves to peers and how it judges catalog heads.

use std::io;
use std::sync::{Arc, Mutex};

use kimquy_catalog::tree::{NodeHash, NodeSource};
use kimquy_catalog::{CatalogHead, CatalogId};
use kimquy_erasure::{HeldShards, LayoutId, ShardId, shard_size};
use kimquy_net::{Provider, ServedShard};
use kimquy_replicate::standing::Standing;
use kimquy_store::Store;

use crate::node::{SharedProfile, SharedRatings, TransferBook};
use crate::{Blocklist, Catalogs};

/// Serves the node's catalog tree nodes, catalog heads and shards.
pub struct NodeProvider {
  catalogs: Catalogs,
  store: Option<Arc<Store>>,
  /// What the node shares of the files it read.
  reads: Option<Arc<Store>>,
  blocklist: Option<Arc<Blocklist>>,
  standing: Option<Arc<Mutex<Standing>>>,
  ratings: SharedRatings,
  transfers: Arc<TransferBook>,
  profile: SharedProfile,
}

impl NodeProvider {
  /// Serves `catalogs`, and shards from `store` when the node holds any.
  pub fn new(catalogs: Catalogs, store: Option<Arc<Store>>) -> Self {
    Self {
      catalogs,
      store,
      reads: None,
      blocklist: None,
      standing: None,
      ratings: SharedRatings::default(),
      transfers: Arc::default(),
      profile: SharedProfile::default(),
    }
  }

  /// Serves holders that passed an audit in `standing` outside the
  /// readers' limits.
  pub fn with_standing(mut self, standing: Arc<Mutex<Standing>>) -> Self {
    self.standing = Some(standing);
    self
  }

  /// Serves the signed ratings in `ratings`, while there are any.
  pub(crate) fn with_ratings(mut self, ratings: SharedRatings) -> Self {
    self.ratings = ratings;
    self
  }

  /// Serves the shards in `reads` beside those of the node's store.
  pub(crate) fn with_reads(mut self, reads: Option<Arc<Store>>) -> Self {
    self.reads = reads;
    self
  }

  /// Tells the name in `profile`, while there is one.
  pub(crate) fn with_profile(mut self, profile: SharedProfile) -> Self {
    self.profile = profile;
    self
  }

  /// Counts the shards it serves in `transfers`.
  pub(crate) fn with_transfers(mut self, transfers: Arc<TransferBook>) -> Self {
    self.transfers = transfers;
    self
  }

  fn stores(&self) -> impl Iterator<Item = &Arc<Store>> {
    self.store.iter().chain(&self.reads)
  }

  /// Serves no shard of a file `blocklist` blocks, and claims none.
  pub fn with_blocklist(mut self, blocklist: Arc<Blocklist>) -> Self {
    self.blocklist = Some(blocklist);
    self
  }

  fn blocked(&self, content: &[u8; 32]) -> bool {
    self
      .blocklist
      .as_ref()
      .is_some_and(|b| b.contains(&kimquy_content::ContentId(*content)))
  }
}

impl Provider for NodeProvider {
  fn audited_holder(&self, peer: &[u8; 32]) -> bool {
    self
      .standing
      .as_ref()
      .is_some_and(|standing| crate::lock(standing).proven(peer))
  }

  fn ratings(&self) -> Option<Vec<u8>> {
    crate::lock(&self.ratings).clone()
  }

  fn profile(&self) -> Option<Vec<u8>> {
    crate::lock(&self.profile).clone()
  }

  fn served(&self, shard: ServedShard) {
    let content = shard.id.content_id;
    let (route, bytes) = (shard.route, shard.bytes);
    self
      .transfers
      .sent(content, shard.peer, route, bytes, shard.began);
  }

  /// Catalog tree nodes, then layout records; both are named by their hash.
  fn object(&self, hash: &[u8; 32]) -> io::Result<Option<Vec<u8>>> {
    let tree_node = self.catalogs.nodes().node(&NodeHash(*hash));
    if let Some(node) = tree_node.map_err(io::Error::other)? {
      return Ok(Some(node));
    }
    for store in self.stores() {
      let layout = store.layout_bytes(&LayoutId(*hash));
      if let Some(bytes) = layout.map_err(io::Error::other)? {
        return Ok(Some(bytes));
      }
    }
    Ok(None)
  }

  fn object_part(&self, hash: &[u8; 32], from: u64, len: usize) -> io::Result<Option<Vec<u8>>> {
    // Layout records of large files are read a part at a time.
    for store in self.stores() {
      let part = store.layout_part(&LayoutId(*hash), from, len);
      if let Some(part) = part.map_err(io::Error::other)? {
        return Ok(Some(part));
      }
    }
    let node = self.catalogs.nodes().node(&NodeHash(*hash));
    Ok(node.map_err(io::Error::other)?.map(|bytes| {
      let start = usize::try_from(from).map_or(bytes.len(), |from| from.min(bytes.len()));
      let end = bytes.len().min(start.saturating_add(len));
      bytes[start..end].to_vec()
    }))
  }

  fn shard(&self, id: ShardId) -> io::Result<Option<Vec<u8>>> {
    if self.blocked(&id.content_id.0) {
      return Ok(None);
    }
    for store in self.stores() {
      if let Some(shard) = store.get_shard(id).map_err(io::Error::other)? {
        return Ok(Some(shard));
      }
    }
    Ok(None)
  }

  fn shard_size(&self, id: ShardId) -> Option<usize> {
    let shape = self
      .stores()
      .find_map(|store| store.shape(id.content_id).ok().flatten())?;
    let group = shape.group_len(id.group as usize)?;
    Some(shard_size(group, shape.params))
  }

  fn held(&self, content: &[u8; 32], from: u32) -> io::Result<HeldShards> {
    let mut held = HeldShards::default();
    if self.blocked(content) {
      return Ok(held);
    }
    for store in self.stores() {
      let kept = store.held(kimquy_content::ContentId(*content), from);
      held = held.union(kept.map_err(io::Error::other)?);
    }
    Ok(held)
  }

  fn head(&self, catalog: &[u8; 32]) -> io::Result<Option<Vec<u8>>> {
    match self
      .catalogs
      .head(&CatalogId(*catalog))
      .map_err(io::Error::other)?
    {
      Some(head) => head.encode().map(Some).map_err(io::Error::other),
      None => Ok(None),
    }
  }

  /// Keeps a head for the DHT only when its owner chain verifies and it
  /// belongs to the catalog it is stored under; merging keeps what counts.
  fn merge_head(
    &self,
    catalog: &[u8; 32],
    existing: Option<&[u8]>,
    incoming: &[u8],
  ) -> io::Result<Option<Vec<u8>>> {
    let Ok(incoming) = CatalogHead::decode(incoming) else {
      return Ok(None);
    };
    if incoming.catalog().ok() != Some(CatalogId(*catalog)) || incoming.verify().is_err() {
      return Ok(None);
    }
    let merged = match existing.and_then(|e| CatalogHead::decode(e).ok()) {
      Some(kept) => kept.merge(&incoming),
      None => incoming.merge(&incoming),
    };
    Ok(merged.and_then(|m| m.encode()).ok())
  }
}
