//! The [`Provider`] trait: what a node serves to peers.

use std::io;

use kimquy_content::HASH_LEN;
use kimquy_erasure::ShardId;

/// What a node serves to peers. Each method returns `None` for anything the
/// node does not hold or may not share. Methods run on a blocking thread.
pub trait Provider: Send + Sync + 'static {
  /// Bytes whose BLAKE3 hash is `hash`.
  fn object(&self, hash: &[u8; HASH_LEN]) -> io::Result<Option<Vec<u8>>>;
  /// A shard of a file.
  fn shard(&self, id: ShardId) -> io::Result<Option<Vec<u8>>>;
  /// What the node knows of a catalog's headers and branch roots.
  fn head(&self, catalog: &[u8; HASH_LEN]) -> io::Result<Option<Vec<u8>>>;
  /// The `(group, index)` of every shard of the file `content` the node can serve.
  fn held(&self, content: &[u8; HASH_LEN]) -> io::Result<Vec<(u32, u16)>> {
    let _ = content;
    Ok(Vec::new())
  }
  /// Whether `peer` is a holder this node has audited. Such a peer is served
  /// under `serve.upload_rate` alone, outside the readers' limits. It is
  /// asked once per response, so it answers without blocking.
  fn audited_holder(&self, peer: &[u8; HASH_LEN]) -> bool {
    let _ = peer;
    false
  }
  /// The node's signed [`crate::ratings::Ratings`], encoded, when it shares
  /// them. Answers without blocking.
  fn ratings(&self) -> Option<Vec<u8>> {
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
