//! The [`Provider`] trait: what a node serves to peers.

use std::io;
use std::time::Instant;

use kimquy_content::HASH_LEN;
use kimquy_erasure::{HeldShards, ShardId};

use crate::Route;

/// A shard a peer fetched from this node.
#[derive(Debug, Clone)]
pub struct ServedShard {
  /// The shard.
  pub id: ShardId,
  /// The peer's public key.
  pub peer: [u8; HASH_LEN],
  /// How the connection reaches the peer.
  pub route: Option<Route>,
  /// Bytes of the shard.
  pub bytes: usize,
  /// When the node began to send it.
  pub began: Instant,
}

/// What a node serves to peers. Each method returns `None` for anything the
/// node does not hold or may not share. Methods run on a blocking thread.
pub trait Provider: Send + Sync + 'static {
  /// Bytes whose BLAKE3 hash is `hash`.
  fn object(&self, hash: &[u8; HASH_LEN]) -> io::Result<Option<Vec<u8>>>;
  /// At most `len` of those bytes, from byte `from` on; none past the end.
  /// A provider that keeps large objects reads only the part.
  fn object_part(
    &self,
    hash: &[u8; HASH_LEN],
    from: u64,
    len: usize,
  ) -> io::Result<Option<Vec<u8>>> {
    Ok(self.object(hash)?.map(|bytes| {
      let from = usize::try_from(from).map_or(bytes.len(), |from| from.min(bytes.len()));
      let end = bytes.len().min(from.saturating_add(len));
      bytes[from..end].to_vec()
    }))
  }
  /// A shard of a file.
  fn shard(&self, id: ShardId) -> io::Result<Option<Vec<u8>>>;
  /// The bytes shard `id` takes, when the node can tell without reading it.
  /// The network layer keeps room in memory for it, and for the largest shard
  /// there is when this is `None`.
  fn shard_size(&self, id: ShardId) -> Option<usize> {
    let _ = id;
    None
  }
  /// What the node knows of a catalog's headers and branch roots.
  fn head(&self, catalog: &[u8; HASH_LEN]) -> io::Result<Option<Vec<u8>>>;
  /// The shards of the file `content` the node can serve of the groups from
  /// `from` on; all of them, or a part that says where the next begins.
  fn held(&self, content: &[u8; HASH_LEN], from: u32) -> io::Result<HeldShards> {
    let _ = (content, from);
    Ok(HeldShards::default())
  }
  /// Whether `peer` is a holder this node has audited. Such a peer is served
  /// under `serve.upload_rate` alone, outside the readers' limits. It is
  /// asked once per response, so it answers without blocking.
  fn audited_holder(&self, peer: &[u8; HASH_LEN]) -> bool {
    let _ = peer;
    false
  }
  /// Tells that `shard` went to a peer. Answers without blocking.
  fn served(&self, shard: ServedShard) {
    let _ = shard;
  }
  /// The node's signed [`crate::ratings::Ratings`], encoded, when it shares
  /// them. Answers without blocking.
  fn ratings(&self) -> Option<Vec<u8>> {
    None
  }
  /// The node's [`crate::profile::Profile`], encoded, when its operator chose
  /// a name. Answers without blocking.
  fn profile(&self) -> Option<Vec<u8>> {
    None
  }
  /// Merges a catalog head received from the DHT with the one kept for
  /// `catalog`, after checking it. Returns the head to keep, or `None` to
  /// refuse `incoming` and keep `existing`.
  fn merge_head(
    &self,
    catalog: &[u8; HASH_LEN],
    existing: Option<&[u8]>,
    incoming: &[u8],
  ) -> io::Result<Option<Vec<u8>>>;
}
