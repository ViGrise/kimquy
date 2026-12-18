//! Adapters that let encoding and decoding use the store as a shard sink and source.

use std::io;

use kimquy_erasure::{ShardId, ShardSink, ShardSource};

use super::{Owner, Store, StoreError};

/// Keeps shards produced by encoding on behalf of one owner.
pub struct StoreSink<'a> {
  pub(super) store: &'a Store,
  pub(super) owner: Owner,
}

impl ShardSink for StoreSink<'_> {
  fn put(&mut self, id: ShardId, shard: &[u8]) -> io::Result<()> {
    self
      .store
      .put_shard(self.owner, id, shard)
      .map_err(io::Error::other)
  }
}

/// A corrupt shard counts as missing: decoding then rebuilds from others.
impl ShardSource for &Store {
  fn get(&mut self, id: ShardId) -> io::Result<Option<Vec<u8>>> {
    match self.get_shard(id) {
      Ok(shard) => Ok(shard),
      Err(StoreError::Corrupt(_)) => Ok(None),
      Err(e) => Err(io::Error::other(e)),
    }
  }
}
