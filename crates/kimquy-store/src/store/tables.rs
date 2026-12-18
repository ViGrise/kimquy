//! Index table definitions and key helpers.

use kimquy_content::{ContentId, HASH_LEN};
use kimquy_erasure::ShardId;
use redb::{TableDefinition, WriteTransaction};

use super::{Hash, PackLocation, StoreError};

/// Shard ID (ContentID, group, index) to the hash of the shard's bytes.
pub(super) const SHARDS: TableDefinition<(Hash, u32, u16), Hash> = TableDefinition::new("shards");
/// Shard hash to the number of shard IDs that point at it.
pub(super) const BLOBS: TableDefinition<Hash, u32> = TableDefinition::new("blobs");
/// Shard hash to where a short shard's bytes are in the packs.
pub(super) const PACKED: TableDefinition<Hash, PackLocation> = TableDefinition::new("packed");
/// Pack number to the bytes of its entries that nothing references.
pub(super) const PACK_DEAD: TableDefinition<u32, u64> = TableDefinition::new("pack_dead");
/// ContentID to the ID of the layout the store holds for it.
pub(super) const LAYOUTS: TableDefinition<Hash, Hash> = TableDefinition::new("layouts");
/// (ContentID, owner) for every owner that keeps a file.
pub(super) const OWNERS: TableDefinition<(Hash, Hash), ()> = TableDefinition::new("owners");
/// ContentID of a whole file to its path under `files/`, size and
/// modification time in nanoseconds.
pub(super) const WHOLE: TableDefinition<Hash, (&str, u64, u64)> = TableDefinition::new("whole");
/// ContentID of a compressed whole file to its cached frame table.
/// ContentID of a whole file kept outside the store, such as in a publish
/// folder, to its absolute path, size and modification time in nanoseconds.
/// Reindexing keeps these entries: the store folder holds no copy to find.
pub(super) const LINKED: TableDefinition<Hash, (&str, u64, u64)> = TableDefinition::new("linked");
pub(super) const FRAMES: TableDefinition<Hash, &[u8]> = TableDefinition::new("frames");

pub(super) fn create_tables(txn: &WriteTransaction) -> Result<(), StoreError> {
  txn.open_table(SHARDS)?;
  txn.open_table(BLOBS)?;
  txn.open_table(PACKED)?;
  txn.open_table(PACK_DEAD)?;
  txn.open_table(LAYOUTS)?;
  txn.open_table(OWNERS)?;
  txn.open_table(WHOLE)?;
  txn.open_table(FRAMES)?;
  txn.open_table(LINKED)?;
  Ok(())
}

pub(super) fn shard_key(id: ShardId) -> (Hash, u32, u16) {
  (id.content_id.0, id.group, id.index)
}

pub(super) fn content_range(content: ContentId) -> std::ops::RangeInclusive<(Hash, u32, u16)> {
  (content.0, 0, 0)..=(content.0, u32::MAX, u16::MAX)
}

pub(super) fn owner_range(content: ContentId) -> std::ops::RangeInclusive<(Hash, Hash)> {
  (content.0, [0; HASH_LEN])..=(content.0, [u8::MAX; HASH_LEN])
}
