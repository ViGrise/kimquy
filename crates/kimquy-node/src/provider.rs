//! What a node serves to peers and how it judges catalog heads.

use std::io;
use std::sync::Arc;

use kimquy_catalog::tree::{NodeHash, NodeSource};
use kimquy_catalog::{CatalogHead, CatalogId};
use kimquy_erasure::ShardId;
use kimquy_net::Provider;
use kimquy_store::Store;

use crate::Catalogs;

/// Serves the node's catalog tree nodes, catalog heads and shards.
pub struct NodeProvider {
  catalogs: Catalogs,
  store: Option<Arc<Store>>,
}

impl NodeProvider {
  /// Serves `catalogs`, and shards from `store` when the node holds any.
  pub fn new(catalogs: Catalogs, store: Option<Arc<Store>>) -> Self {
    Self { catalogs, store }
  }
}

impl Provider for NodeProvider {
  fn object(&self, hash: &[u8; 32]) -> io::Result<Option<Vec<u8>>> {
    self
      .catalogs
      .nodes()
      .node(&NodeHash(*hash))
      .map_err(io::Error::other)
  }

  fn shard(&self, id: ShardId) -> io::Result<Option<Vec<u8>>> {
    match &self.store {
      Some(store) => store.get_shard(id).map_err(io::Error::other),
      None => Ok(None),
    }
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
