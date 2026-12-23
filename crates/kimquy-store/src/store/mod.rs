//! The store folder and its index.
//!
//! Every durable fact is a plain file: layout records, owner lists, shard
//! files, packs and whole files. The `redb` index is a cache over them, and
//! [`Store::reindex`] rebuilds it from the folder.

mod compressed;
mod error;
mod layouts;
mod pack;
mod reindex;
mod sink;
mod tables;
mod whole;

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use kimquy_content::{BlockSize, ContentId, HASH_LEN, replace_file, replace_file_synced};
use kimquy_erasure::{HeldShards, LayoutId, LayoutRecord, LayoutShape, ShardId};
use redb::{Database, ReadableDatabase, ReadableTable, WriteTransaction};

use compressed::CompressedFrames;
pub use error::StoreError;
pub use layouts::LayoutCache;
use pack::{ENTRY_HEADER, PackLocation, Packs};
pub use reindex::ReindexReport;
pub use sink::StoreSink;
use tables::{
  BLOBS, FRAMES, LAYOUTS, LINKED, OWNERS, PACK_DEAD, PACKED, SHARDS, WHOLE, content_range,
  create_tables, owner_range, shard_key,
};
pub use whole::LinkedFile;

type Hash = [u8; HASH_LEN];

/// Groups that [`Store::held`] lists at a time when it holds single shards.
const HELD_RUNS: usize = 1 << 16;

/// Who keeps a file in the store: a subscribed catalog, by its CatalogID, or
/// a pin. A file stays while any owner keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Owner(pub [u8; HASH_LEN]);

/// The store folder of a node.
pub struct Store {
  root: PathBuf,
  db: Database,
  packs: Mutex<Packs>,
  layouts: Mutex<LayoutCache<ContentId>>,
  /// The sizes of every file whose layout was read.
  shapes: Mutex<HashMap<ContentId, LayoutShape>>,
  compressed: CompressedFrames,
  /// Held while files and the index change together, so a file that one
  /// caller deletes is never the one another just wrote, and a reindex sees a
  /// folder that stands still.
  changing: Mutex<()>,
  /// Whole files that gave a wrong shard and hash to their ContentID all the
  /// same, as after the encoder changed.
  intact: Mutex<HashSet<ContentId>>,
}

/// Names a store whose index is being rebuilt. While it exists the index may
/// lack what the folder holds.
const REBUILDING: &str = "index.rebuilding";

impl Store {
  /// Opens the store in `root`, creating it if needed. Without an index but
  /// with files in the folder, or after a rebuild that did not end, rebuilds
  /// the index first.
  pub fn open(root: &Path) -> Result<Self, StoreError> {
    for dir in ["layouts", "owners", "shards", "files"] {
      fs::create_dir_all(root.join(dir))?;
    }
    let index = root.join("index.redb");
    let marker = root.join(REBUILDING);
    let rebuild =
      marker.exists() || !index.exists() && fs::read_dir(root.join("layouts"))?.next().is_some();
    if rebuild {
      replace_file_synced(&marker, b"")?;
    }
    let db = Database::create(&index)?;
    let txn = db.begin_write()?;
    create_tables(&txn)?;
    txn.commit()?;
    let store = Self {
      root: root.to_path_buf(),
      db,
      packs: Mutex::new(Packs::open(root.join("packs"))?),
      layouts: Mutex::default(),
      shapes: Mutex::default(),
      compressed: CompressedFrames::new(),
      changing: Mutex::default(),
      intact: Mutex::default(),
    };
    if rebuild {
      store.reindex()?;
      remove_if_present(&marker)?;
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

  /// At most `len` bytes of the encoded layout record with `id`, from byte
  /// `from` on.
  pub fn layout_part(
    &self,
    id: &LayoutId,
    from: u64,
    len: usize,
  ) -> Result<Option<Vec<u8>>, StoreError> {
    let mut file = match File::open(self.layout_path(&id.0)) {
      Ok(file) => file,
      Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
      Err(e) => return Err(e.into()),
    };
    file.seek(SeekFrom::Start(from))?;
    let mut part = Vec::new();
    file.take(len as u64).read_to_end(&mut part)?;
    Ok(Some(part))
  }

  /// Keeps the layout record of a file, or writes it again when its file was
  /// lost or damaged. Refuses a layout that differs from one the store already
  /// holds for the same ContentID.
  pub fn put_layout(&self, layout: &LayoutRecord) -> Result<LayoutId, StoreError> {
    let id = layout.id()?;
    let content = layout.content_id();
    let _changing = self.changing();
    let txn = self.db.begin_write()?;
    {
      let mut layouts = txn.open_table(LAYOUTS)?;
      match layouts.get(content.0)?.map(|v| v.value()) {
        Some(existing) if existing != id.0 => return Err(StoreError::LayoutConflict(content)),
        Some(_) if self.layout(content)?.is_some() => return Ok(id),
        _ => {}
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
    replace_file_synced(&self.layout_path(&id.0), &layout.encode()?)?;
    txn.commit()?;
    self.remember(content, Arc::new(layout.clone()));
    Ok(id)
  }

  /// The layout the store holds for a file. A record whose file is gone or
  /// damaged counts as missing, so it is fetched again.
  pub fn layout(&self, content: ContentId) -> Result<Option<Arc<LayoutRecord>>, StoreError> {
    if let Some(layout) = self.cache().get(&content) {
      return Ok(Some(layout));
    }
    let txn = self.db.begin_read()?;
    let Some(id) = txn.open_table(LAYOUTS)?.get(content.0)?.map(|v| v.value()) else {
      return Ok(None);
    };
    let bytes = match fs::read(self.layout_path(&id)) {
      Ok(bytes) if blake3::hash(&bytes).as_bytes() == &id => bytes,
      Ok(_) => return Ok(None),
      Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
      Err(e) => return Err(e.into()),
    };
    let layout = Arc::new(LayoutRecord::decode(&bytes)?);
    self.remember(content, layout.clone());
    Ok(Some(layout))
  }

  /// The sizes of a file whose layout the store holds, which it keeps in
  /// memory once read.
  pub fn shape(&self, content: ContentId) -> Result<Option<LayoutShape>, StoreError> {
    if let Some(shape) = self.shapes().get(&content) {
      return Ok(Some(*shape));
    }
    Ok(self.layout(content)?.map(|layout| layout.shape()))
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
    if self.whole_entry(id.content_id)?.is_some() && !self.forget_changed_whole(id.content_id)? {
      return self.add_owner(owner, id.content_id);
    }
    let _changing = self.changing();
    let packed = shard.len() < BlockSize::MIN.bytes();
    let location = if packed {
      self.pack_location(&hash, shard)?
    } else {
      None
    };
    if !packed {
      replace_file(&self.blob_path(&hash), shard)?;
    }
    let txn = self.db.begin_write()?;
    let mut released = None;
    let owned = txn
      .open_table(OWNERS)?
      .insert((id.content_id.0, owner.0), ())?
      .is_some();
    {
      let mut shards = txn.open_table(SHARDS)?;
      if let Some(location) = location {
        let mut packed = txn.open_table(PACKED)?;
        let earlier = packed.insert(hash, location)?.map(|v| v.value());
        if let Some(earlier) = earlier.filter(|earlier| *earlier != location) {
          add_dead(&txn, earlier)?;
        }
      }
      let previous = shards.insert(shard_key(id), hash)?.map(|v| v.value());
      if previous != Some(hash) {
        let mut blobs = txn.open_table(BLOBS)?;
        let count = blobs.get(hash)?.map_or(0, |v| v.value());
        blobs.insert(hash, count + 1)?;
        if let Some(old) = previous {
          released = decrement(&txn, &mut blobs, old)?;
        }
      }
    }
    txn.commit()?;
    self.remove_blob_file(released)?;
    if !owned {
      self.write_owners(id.content_id)?;
    }
    Ok(())
  }

  /// Returns shard `id`, checked against its hash, or `None` if the store
  /// does not hold it. The store forgets a shard that fails, and a whole file
  /// of its own that changed, so replication fetches them again.
  pub fn get_shard(&self, id: ShardId) -> Result<Option<Vec<u8>>, StoreError> {
    let read = self.read_shard(id);
    if matches!(read, Err(StoreError::Corrupt(_))) {
      if self.whole_entry(id.content_id)?.is_some() {
        self.forget_damaged_whole(id.content_id)?;
      } else {
        self.remove_shard(id)?;
      }
    }
    read
  }

  fn read_shard(&self, id: ShardId) -> Result<Option<Vec<u8>>, StoreError> {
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
    let _changing = self.changing();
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

  /// The shards of a file the store can serve of the groups from `from` on:
  /// all of them, or the first [`HELD_RUNS`] runs.
  pub fn held(&self, content: ContentId, from: u32) -> Result<HeldShards, StoreError> {
    if self.whole_entry(content)?.is_some() {
      let shape = self.shape(content)?.ok_or(StoreError::NoLayout(content))?;
      let groups = u32::try_from(shape.group_count()).unwrap_or(u32::MAX);
      let rest = groups.saturating_sub(from);
      return Ok(HeldShards::whole(from, rest, shape.params));
    }
    let txn = self.db.begin_read()?;
    let table = txn.open_table(SHARDS)?;
    let (mut shards, mut groups, mut last, mut next) = (Vec::new(), 0, None, None);
    for entry in table.range((content.0, from, 0)..=(content.0, u32::MAX, u16::MAX))? {
      let (_, group, index) = entry?.0.value();
      if last != Some(group) {
        if groups == HELD_RUNS {
          next = Some(group);
          break;
        }
        groups += 1;
        last = Some(group);
      }
      shards.push((group, index));
    }
    let mut held = HeldShards::from_sorted(shards);
    if let Some(next) = next {
      held.cut(next);
    }
    Ok(held)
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
  /// deletes the file's shards, whole file under `files/`, layout record and
  /// owner list, and forgets a linked whole file without touching it. Returns
  /// how many shards were deleted.
  pub fn release(&self, owner: Owner, content: ContentId) -> Result<usize, StoreError> {
    let _changing = self.changing();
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
          .map(|v| self.in_store(v.value()));
        txn.open_table(FRAMES)?.remove(content.0)?;
        txn.open_table(LINKED)?.remove(content.0)?;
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
      self.shapes().remove(&content);
      remove_if_present(&self.owners_path(content))?;
      if let Some(id) = layout_id {
        remove_if_present(&self.layout_path(&id))?;
      }
      // A file that changed may be another one that has the path since.
      if let Some(whole) = whole.filter(WholeEntry::is_unchanged) {
        remove_if_present(&whole.path)?;
      }
    } else {
      self.write_owners(content)?;
    }
    Ok(deleted)
  }

  /// Rewrites packs whose unreferenced entries take more than half their
  /// size, and returns how many packs were rewritten.
  pub fn compact_packs(&self) -> Result<usize, StoreError> {
    let _changing = self.changing();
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
        let live: Vec<(Hash, PackLocation)> = packed
          .iter()?
          .filter_map(|e| e.ok().map(|(k, v)| (k.value(), v.value())))
          .filter(|(_, location)| location.0 == number)
          .collect();
        // A pack that cannot be read whole stays, with what still reads.
        let Ok(live) = live
          .into_iter()
          .map(|(hash, location)| Ok((hash, packs.read(location)?)))
          .collect::<io::Result<Vec<_>>>()
        else {
          continue;
        };
        if number == packs.current() {
          packs.start_new();
        }
        for (hash, bytes) in live {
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
    Ok(replace_file(&self.owners_path(content), text.as_bytes())?)
  }

  /// Appends a short shard to the current pack unless a pack has it intact.
  fn pack_location(&self, hash: &Hash, shard: &[u8]) -> Result<Option<PackLocation>, StoreError> {
    let txn = self.db.begin_read()?;
    let known = txn.open_table(PACKED)?.get(*hash)?.map(|v| v.value());
    let mut packs = self.lock_packs();
    if let Some(location) = known
      && packs.read(location).is_ok_and(|bytes| bytes == shard)
    {
      return Ok(Some(location));
    }
    Ok(Some(packs.append(hash, shard)?))
  }

  fn whole_entry(&self, content: ContentId) -> Result<Option<WholeEntry>, StoreError> {
    let txn = self.db.begin_read()?;
    if let Some(v) = txn.open_table(WHOLE)?.get(content.0)? {
      return Ok(Some(self.in_store(v.value())));
    }
    let linked = txn.open_table(LINKED)?.get(content.0)?.map(|v| {
      let (path, size, mtime) = v.value();
      WholeEntry {
        path: PathBuf::from(path),
        size,
        mtime,
      }
    });
    Ok(linked)
  }

  /// The entry of a whole file under `files/`, as the index has it.
  fn in_store(&self, (path, size, mtime): (&str, u64, u64)) -> WholeEntry {
    WholeEntry {
      path: self.root.join("files").join(path),
      size,
      mtime,
    }
  }

  fn changing(&self) -> MutexGuard<'_, ()> {
    self
      .changing
      .lock()
      .unwrap_or_else(|poisoned| poisoned.into_inner())
  }

  fn remember(&self, content: ContentId, layout: Arc<LayoutRecord>) {
    self.shapes().insert(content, layout.shape());
    self.cache().insert(content, layout);
  }

  fn shapes(&self) -> MutexGuard<'_, HashMap<ContentId, LayoutShape>> {
    self
      .shapes
      .lock()
      .unwrap_or_else(|poisoned| poisoned.into_inner())
  }

  fn cache(&self) -> MutexGuard<'_, LayoutCache<ContentId>> {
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
#[derive(PartialEq, Eq)]
struct WholeEntry {
  path: PathBuf,
  size: u64,
  mtime: u64,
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
  let Some(location) = txn.open_table(PACKED)?.remove(hash)?.map(|v| v.value()) else {
    return Ok(Some(hash));
  };
  add_dead(txn, location)?;
  Ok(None)
}

/// Counts the bytes of a pack entry that nothing references any more.
fn add_dead(txn: &WriteTransaction, (number, _, len): PackLocation) -> Result<(), StoreError> {
  let mut dead = txn.open_table(PACK_DEAD)?;
  let total = dead.get(number)?.map_or(0, |v| v.value()) + ENTRY_HEADER + u64::from(len);
  dead.insert(number, total)?;
  Ok(())
}

fn hex(bytes: &[u8]) -> String {
  let mut out = String::with_capacity(bytes.len() * 2);
  let _ = kimquy_content::write_hex(&mut out, bytes);
  out
}

fn remove_if_present(path: &Path) -> Result<(), StoreError> {
  match fs::remove_file(path) {
    Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
    _ => Ok(()),
  }
}

#[cfg(test)]
mod tests;
