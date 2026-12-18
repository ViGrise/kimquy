//! The store folder and its index.
//!
//! Every durable fact is a plain file: layout records, owner lists, shard
//! files, packs and whole files. The `redb` index is a cache over them, and
//! [`Store::reindex`] rebuilds it from the folder.

mod pack;
mod reindex;
mod whole;

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use kimquy_content::{BLOCK_SIZE, ContentError, ContentId, HASH_LEN};
use kimquy_erasure::{ErasureError, LayoutId, LayoutRecord, ShardId, ShardSink, ShardSource};
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition, WriteTransaction};

use pack::{ENTRY_HEADER, PackLocation, Packs};
pub use reindex::ReindexReport;

type Hash = [u8; HASH_LEN];

/// Shard ID (ContentID, group, index) to the hash of the shard's bytes.
const SHARDS: TableDefinition<(Hash, u32, u16), Hash> = TableDefinition::new("shards");
/// Shard hash to the number of shard IDs that point at it.
const BLOBS: TableDefinition<Hash, u32> = TableDefinition::new("blobs");
/// Shard hash to where a short shard's bytes are in the packs.
const PACKED: TableDefinition<Hash, PackLocation> = TableDefinition::new("packed");
/// Pack number to the bytes of its entries that nothing references.
const PACK_DEAD: TableDefinition<u32, u64> = TableDefinition::new("pack_dead");
/// ContentID to the ID of the layout the store holds for it.
const LAYOUTS: TableDefinition<Hash, Hash> = TableDefinition::new("layouts");
/// (ContentID, owner) for every owner that keeps a file.
const OWNERS: TableDefinition<(Hash, Hash), ()> = TableDefinition::new("owners");
/// ContentID of a whole file to its path under `files/`, size and
/// modification time in nanoseconds.
const WHOLE: TableDefinition<Hash, (&str, u64, u64)> = TableDefinition::new("whole");
/// ContentID of a compressed whole file to its cached frame table.
const FRAMES: TableDefinition<Hash, &[u8]> = TableDefinition::new("frames");

/// Who keeps a file in the store: a subscribed catalog, by its CatalogID, or
/// a pin. A file stays while any owner keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Owner(pub [u8; HASH_LEN]);

/// Errors from the store.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
  /// Reading or writing a file failed.
  #[error("I/O error: {0}")]
  Io(#[from] io::Error),
  /// The index database failed.
  #[error("index error: {0}")]
  Index(String),
  /// A stored shard or whole file no longer matches its hash.
  #[error("shard {0:?} is corrupt or its whole file changed")]
  Corrupt(ShardId),
  /// A shard does not match the layout the store holds for its file.
  #[error("shard {0:?} does not match the layout of its file")]
  Mismatch(ShardId),
  /// The store already holds a different layout for this file.
  #[error("the store holds another layout for {0}")]
  LayoutConflict(ContentId),
  /// The store holds no layout for this file.
  #[error("no layout for {0}")]
  NoLayout(ContentId),
  /// A whole file path is absolute or leaves the `files` folder.
  #[error("unsafe file path {0}")]
  UnsafePath(String),
  /// A whole file does not hash to its ContentID, or cannot be regenerated
  /// into the stored stream its layout describes.
  #[error("whole file does not match {0}")]
  WholeFileMismatch(ContentId),
  /// Hashing, compressing or decompressing failed.
  #[error(transparent)]
  Content(#[from] ContentError),
  /// Encoding or reading a layout failed.
  #[error(transparent)]
  Erasure(#[from] ErasureError),
}

macro_rules! index_error {
  ($($t:ty),*) => {$(
    impl From<$t> for StoreError {
      fn from(e: $t) -> Self {
        StoreError::Index(e.to_string())
      }
    }
  )*};
}
index_error!(
  redb::DatabaseError,
  redb::TransactionError,
  redb::TableError,
  redb::StorageError,
  redb::CommitError
);

/// The store folder of a node.
pub struct Store {
  root: PathBuf,
  db: Database,
  packs: Mutex<Packs>,
  layouts: Mutex<HashMap<ContentId, Arc<LayoutRecord>>>,
}

impl Store {
  /// Opens the store in `root`, creating it if needed. Without an index but
  /// with files in the folder, rebuilds the index first.
  pub fn open(root: &Path) -> Result<Self, StoreError> {
    for dir in ["layouts", "owners", "shards", "files"] {
      fs::create_dir_all(root.join(dir))?;
    }
    let index = root.join("index.redb");
    let rebuild = !index.exists() && fs::read_dir(root.join("layouts"))?.next().is_some();
    let db = Database::create(&index)?;
    let txn = db.begin_write()?;
    create_tables(&txn)?;
    txn.commit()?;
    let store = Self {
      root: root.to_path_buf(),
      db,
      packs: Mutex::new(Packs::open(root.join("packs"))?),
      layouts: Mutex::new(HashMap::new()),
    };
    if rebuild {
      store.reindex()?;
    }
    Ok(store)
  }

  /// The encoded layout record with `id`, as kept in the folder, for peers
  /// that ask for it by hash.
  pub fn layout_bytes(&self, id: &LayoutId) -> Result<Option<Vec<u8>>, StoreError> {
    match fs::read(self.layout_path(&id.0)) {
      Ok(bytes) => Ok(Some(bytes)),
      Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
      Err(e) => Err(e.into()),
    }
  }

  /// Keeps the layout record of a file. Refuses a layout that differs from
  /// one the store already holds for the same ContentID.
  pub fn put_layout(&self, layout: &LayoutRecord) -> Result<LayoutId, StoreError> {
    let id = layout.id()?;
    let content = layout.content_id();
    let txn = self.db.begin_write()?;
    {
      let mut layouts = txn.open_table(LAYOUTS)?;
      match layouts.get(content.0)?.map(|v| v.value()) {
        Some(existing) if existing != id.0 => return Err(StoreError::LayoutConflict(content)),
        Some(_) => return Ok(id),
        None => {}
      }
      let shards = txn.open_table(SHARDS)?;
      for entry in shards.range(content_range(content))? {
        let (key, hash) = entry?;
        let (_, group, index) = key.value();
        if layout.shard_hash(group as usize, index as usize) != Some(&hash.value()) {
          return Err(StoreError::LayoutConflict(content));
        }
      }
      layouts.insert(content.0, id.0)?;
    }
    write_atomic(&self.layout_path(&id.0), &layout.encode()?)?;
    txn.commit()?;
    self.cache().insert(content, Arc::new(layout.clone()));
    Ok(id)
  }

  /// The layout the store holds for a file.
  pub fn layout(&self, content: ContentId) -> Result<Option<Arc<LayoutRecord>>, StoreError> {
    if let Some(layout) = self.cache().get(&content) {
      return Ok(Some(layout.clone()));
    }
    let txn = self.db.begin_read()?;
    let Some(id) = txn.open_table(LAYOUTS)?.get(content.0)?.map(|v| v.value()) else {
      return Ok(None);
    };
    let layout = Arc::new(LayoutRecord::decode(&fs::read(self.layout_path(&id))?)?);
    self.cache().insert(content, layout.clone());
    Ok(Some(layout))
  }

  /// Keeps `shard` as shard `id` on behalf of `owner`. When the store holds
  /// the file's layout, the shard must match it.
  pub fn put_shard(&self, owner: Owner, id: ShardId, shard: &[u8]) -> Result<(), StoreError> {
    let hash = *blake3::hash(shard).as_bytes();
    if let Some(layout) = self.layout(id.content_id)?
      && layout.shard_hash(id.group as usize, usize::from(id.index)) != Some(&hash)
    {
      return Err(StoreError::Mismatch(id));
    }
    if self.whole_entry(id.content_id)?.is_some() {
      return self.add_owner(owner, id.content_id);
    }
    let packed = shard.len() < BLOCK_SIZE;
    let location = if packed {
      self.pack_location(&hash, shard)?
    } else {
      None
    };
    if !packed {
      write_atomic(&self.blob_path(&hash), shard)?;
    }
    let txn = self.db.begin_write()?;
    let mut released = None;
    {
      let mut shards = txn.open_table(SHARDS)?;
      let previous = shards.insert(shard_key(id), hash)?.map(|v| v.value());
      if previous != Some(hash) {
        let mut blobs = txn.open_table(BLOBS)?;
        let count = blobs.get(hash)?.map_or(0, |v| v.value());
        blobs.insert(hash, count + 1)?;
        if let Some(location) = location {
          txn.open_table(PACKED)?.insert(hash, location)?;
        }
        if let Some(old) = previous {
          released = decrement(&txn, &mut blobs, old)?;
        }
      }
    }
    txn.commit()?;
    self.remove_blob_file(released)?;
    self.add_owner(owner, id.content_id)
  }

  /// Returns shard `id`, checked against its hash, or `None` if the store
  /// does not hold it.
  pub fn get_shard(&self, id: ShardId) -> Result<Option<Vec<u8>>, StoreError> {
    if let Some(entry) = self.whole_entry(id.content_id)? {
      return self.shard_from_whole(id, &entry).map(Some);
    }
    let txn = self.db.begin_read()?;
    let Some(hash) = txn
      .open_table(SHARDS)?
      .get(shard_key(id))?
      .map(|v| v.value())
    else {
      return Ok(None);
    };
    let location = txn.open_table(PACKED)?.get(hash)?.map(|v| v.value());
    let read = match location {
      Some(location) => self.lock_packs().read(location),
      None => fs::read(self.blob_path(&hash)),
    };
    let bytes = match read {
      Ok(bytes) => bytes,
      Err(e) if e.kind() == io::ErrorKind::NotFound || e.kind() == io::ErrorKind::UnexpectedEof => {
        return Err(StoreError::Corrupt(id));
      }
      Err(e) => return Err(e.into()),
    };
    if blake3::hash(&bytes).as_bytes() != &hash {
      return Err(StoreError::Corrupt(id));
    }
    Ok(Some(bytes))
  }

  /// Drops shard `id`, for example after placement moves it to another node.
  /// Returns whether the store held it as a shard.
  pub fn remove_shard(&self, id: ShardId) -> Result<bool, StoreError> {
    let txn = self.db.begin_write()?;
    let released = {
      let mut shards = txn.open_table(SHARDS)?;
      let Some(hash) = shards.remove(shard_key(id))?.map(|v| v.value()) else {
        return Ok(false);
      };
      let mut blobs = txn.open_table(BLOBS)?;
      decrement(&txn, &mut blobs, hash)?
    };
    txn.commit()?;
    self.remove_blob_file(released)?;
    Ok(true)
  }

  /// IDs of every shard of a file the store can serve. For a whole file this
  /// is every shard of its layout.
  pub fn shards_of(&self, content: ContentId) -> Result<Vec<ShardId>, StoreError> {
    if self.whole_entry(content)?.is_some() {
      let layout = self.layout(content)?.ok_or(StoreError::NoLayout(content))?;
      let total = layout.params().total();
      let mut ids = Vec::with_capacity(layout.group_count() * total);
      for group in 0..layout.group_count() {
        for index in 0..total {
          ids.push(ShardId {
            content_id: content,
            group: group as u32,
            index: index as u16,
          });
        }
      }
      return Ok(ids);
    }
    let txn = self.db.begin_read()?;
    let table = txn.open_table(SHARDS)?;
    let mut ids = Vec::new();
    for entry in table.range(content_range(content))? {
      let (content_id, group, index) = entry?.0.value();
      ids.push(ShardId {
        content_id: ContentId(content_id),
        group,
        index,
      });
    }
    Ok(ids)
  }

  /// The owners that keep a file.
  pub fn owners_of(&self, content: ContentId) -> Result<Vec<Owner>, StoreError> {
    let txn = self.db.begin_read()?;
    let table = txn.open_table(OWNERS)?;
    let mut owners = Vec::new();
    for entry in table.range(owner_range(content))? {
      owners.push(Owner(entry?.0.value().1));
    }
    Ok(owners)
  }

  /// The files `owner` keeps.
  pub fn owned_by(&self, owner: Owner) -> Result<Vec<ContentId>, StoreError> {
    let txn = self.db.begin_read()?;
    let table = txn.open_table(OWNERS)?;
    let mut contents = Vec::new();
    for entry in table.iter()? {
      let (content, holder) = entry?.0.value();
      if holder == owner.0 {
        contents.push(ContentId(content));
      }
    }
    Ok(contents)
  }

  /// Records that `owner` no longer keeps a file. When no owner is left,
  /// deletes the file's shards, whole file, layout record and owner list, and
  /// returns how many shards were deleted.
  pub fn release(&self, owner: Owner, content: ContentId) -> Result<usize, StoreError> {
    let txn = self.db.begin_write()?;
    let mut released = Vec::new();
    let mut deleted = 0;
    let mut whole = None;
    let mut layout_id = None;
    let last_owner_gone;
    {
      let mut owners = txn.open_table(OWNERS)?;
      owners.remove((content.0, owner.0))?;
      last_owner_gone = owners.range(owner_range(content))?.next().is_none();
      if last_owner_gone {
        let mut shards = txn.open_table(SHARDS)?;
        let mut blobs = txn.open_table(BLOBS)?;
        let hashes: Vec<Hash> = shards
          .extract_if(content_range(content), |_, _| true)?
          .map(|e| e.map(|(_, v)| v.value()))
          .collect::<Result<_, _>>()?;
        for hash in hashes {
          deleted += 1;
          released.extend(decrement(&txn, &mut blobs, hash)?);
        }
        whole = txn
          .open_table(WHOLE)?
          .remove(content.0)?
          .map(|v| v.value().0.to_string());
        txn.open_table(FRAMES)?.remove(content.0)?;
        layout_id = txn
          .open_table(LAYOUTS)?
          .remove(content.0)?
          .map(|v| v.value());
      }
    }
    txn.commit()?;
    for hash in released {
      self.remove_blob_file(Some(hash))?;
    }
    if last_owner_gone {
      self.cache().remove(&content);
      remove_if_present(&self.owners_path(content))?;
      if let Some(id) = layout_id {
        remove_if_present(&self.layout_path(&id))?;
      }
      if let Some(path) = whole {
        remove_if_present(&self.root.join("files").join(path))?;
      }
    } else {
      self.write_owners(content)?;
    }
    Ok(deleted)
  }

  /// Rewrites packs whose unreferenced entries take more than half their
  /// size, and returns how many packs were rewritten.
  pub fn compact_packs(&self) -> Result<usize, StoreError> {
    let mut packs = self.lock_packs();
    let txn = self.db.begin_write()?;
    let mut rewritten = Vec::new();
    {
      let mut dead = txn.open_table(PACK_DEAD)?;
      let mut packed = txn.open_table(PACKED)?;
      let candidates: Vec<(u32, u64)> = dead
        .iter()?
        .map(|e| e.map(|(k, v)| (k.value(), v.value())))
        .collect::<Result<_, _>>()?;
      for (number, dead_bytes) in candidates {
        if dead_bytes * 2 <= packs.size(number) {
          continue;
        }
        if number == packs.current() {
          packs.start_new();
        }
        let live: Vec<(Hash, PackLocation)> = packed
          .iter()?
          .filter_map(|e| e.ok().map(|(k, v)| (k.value(), v.value())))
          .filter(|(_, location)| location.0 == number)
          .collect();
        for (hash, location) in live {
          let bytes = packs.read(location)?;
          packed.insert(hash, packs.append(&hash, &bytes)?)?;
        }
        dead.remove(number)?;
        rewritten.push(number);
      }
    }
    txn.commit()?;
    for number in &rewritten {
      remove_if_present(&packs.path(*number))?;
    }
    Ok(rewritten.len())
  }

  /// A sink that keeps encoded shards on behalf of `owner`.
  pub fn sink(&self, owner: Owner) -> StoreSink<'_> {
    StoreSink { store: self, owner }
  }

  fn add_owner(&self, owner: Owner, content: ContentId) -> Result<(), StoreError> {
    let txn = self.db.begin_write()?;
    let added = txn
      .open_table(OWNERS)?
      .insert((content.0, owner.0), ())?
      .is_none();
    txn.commit()?;
    if added {
      self.write_owners(content)?;
    }
    Ok(())
  }

  /// Writes the owner list of a file, one hexadecimal owner per line.
  fn write_owners(&self, content: ContentId) -> Result<(), StoreError> {
    let owners = self.owners_of(content)?;
    if owners.is_empty() {
      return remove_if_present(&self.owners_path(content));
    }
    let text: String = owners.iter().map(|o| format!("{}\n", hex(&o.0))).collect();
    write_atomic(&self.owners_path(content), text.as_bytes())
  }

  /// Appends a short shard to the current pack unless it is packed already.
  fn pack_location(&self, hash: &Hash, shard: &[u8]) -> Result<Option<PackLocation>, StoreError> {
    let txn = self.db.begin_read()?;
    if let Some(location) = txn.open_table(PACKED)?.get(*hash)?.map(|v| v.value()) {
      return Ok(Some(location));
    }
    Ok(Some(self.lock_packs().append(hash, shard)?))
  }

  fn whole_entry(&self, content: ContentId) -> Result<Option<WholeEntry>, StoreError> {
    let txn = self.db.begin_read()?;
    let entry = txn.open_table(WHOLE)?.get(content.0)?.map(|v| {
      let (path, size, mtime) = v.value();
      WholeEntry {
        path: self.root.join("files").join(path),
        size,
        mtime,
      }
    });
    Ok(entry)
  }

  fn cache(&self) -> MutexGuard<'_, HashMap<ContentId, Arc<LayoutRecord>>> {
    self
      .layouts
      .lock()
      .unwrap_or_else(|poisoned| poisoned.into_inner())
  }

  fn lock_packs(&self) -> MutexGuard<'_, Packs> {
    self
      .packs
      .lock()
      .unwrap_or_else(|poisoned| poisoned.into_inner())
  }

  fn blob_path(&self, hash: &Hash) -> PathBuf {
    let hex = hex(hash);
    self
      .root
      .join("shards")
      .join(&hex[..2])
      .join(&hex[2..4])
      .join(hex)
  }

  fn layout_path(&self, id: &Hash) -> PathBuf {
    self.root.join("layouts").join(hex(id))
  }

  fn owners_path(&self, content: ContentId) -> PathBuf {
    self.root.join("owners").join(hex(&content.0))
  }

  fn remove_blob_file(&self, released: Option<Hash>) -> Result<(), StoreError> {
    match released {
      Some(hash) => remove_if_present(&self.blob_path(&hash)),
      None => Ok(()),
    }
  }
}

/// Where a whole file is and what it looked like when it was checked.
struct WholeEntry {
  path: PathBuf,
  size: u64,
  mtime: u64,
}

fn create_tables(txn: &WriteTransaction) -> Result<(), StoreError> {
  txn.open_table(SHARDS)?;
  txn.open_table(BLOBS)?;
  txn.open_table(PACKED)?;
  txn.open_table(PACK_DEAD)?;
  txn.open_table(LAYOUTS)?;
  txn.open_table(OWNERS)?;
  txn.open_table(WHOLE)?;
  txn.open_table(FRAMES)?;
  Ok(())
}

fn shard_key(id: ShardId) -> (Hash, u32, u16) {
  (id.content_id.0, id.group, id.index)
}

fn content_range(content: ContentId) -> std::ops::RangeInclusive<(Hash, u32, u16)> {
  (content.0, 0, 0)..=(content.0, u32::MAX, u16::MAX)
}

fn owner_range(content: ContentId) -> std::ops::RangeInclusive<(Hash, Hash)> {
  (content.0, [0; HASH_LEN])..=(content.0, [u8::MAX; HASH_LEN])
}

/// Lowers the reference count of a shard hash. At zero it drops the hash,
/// counts a packed shard's bytes as dead in its pack, and returns the hash of
/// a shard file so the caller removes the file after the transaction commits.
fn decrement(
  txn: &WriteTransaction,
  blobs: &mut redb::Table<Hash, u32>,
  hash: Hash,
) -> Result<Option<Hash>, StoreError> {
  let count = blobs.get(hash)?.map_or(0, |v| v.value());
  if count > 1 {
    blobs.insert(hash, count - 1)?;
    return Ok(None);
  }
  blobs.remove(hash)?;
  let Some((number, _, len)) = txn.open_table(PACKED)?.remove(hash)?.map(|v| v.value()) else {
    return Ok(Some(hash));
  };
  let mut dead = txn.open_table(PACK_DEAD)?;
  let total = dead.get(number)?.map_or(0, |v| v.value()) + ENTRY_HEADER + u64::from(len);
  dead.insert(number, total)?;
  Ok(None)
}

fn hex(bytes: &[u8]) -> String {
  let mut out = String::with_capacity(bytes.len() * 2);
  let _ = kimquy_content::write_hex(&mut out, bytes);
  out
}

/// Writes a file through a temporary name, so a crash never leaves a partial
/// file under the final name.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
  if let Some(dir) = path.parent() {
    fs::create_dir_all(dir)?;
  }
  let tmp = path.with_extension("tmp");
  fs::write(&tmp, bytes)?;
  fs::rename(&tmp, path)?;
  Ok(())
}

fn remove_if_present(path: &Path) -> Result<(), StoreError> {
  match fs::remove_file(path) {
    Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
    _ => Ok(()),
  }
}

/// Keeps shards produced by encoding on behalf of one owner.
pub struct StoreSink<'a> {
  store: &'a Store,
  owner: Owner,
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

#[cfg(test)]
mod tests;
