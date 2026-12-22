//! Sharing what the node reads (`sharing.reads`): the data shards of each
//! file it read stay in a store of their own, within `sharing.cache`, and
//! are served like any others. A node that gives a catalog no space
//! announces itself with capacity 0, so peers ask it for shards while
//! placement and durability leave it out: what it keeps can go at any time.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use kimquy_bittorrent::PIECE_LEN;
use kimquy_catalog::{CatalogId, CatalogKind, Record};
use kimquy_content::cbor::{CborError, Fields, MapBuilder, canonical_bytes, decode_canonical};
use kimquy_content::{Codec, ContentId, replace_file};
use kimquy_erasure::{LayoutRecord, ShardId, shard_size};
use kimquy_store::{Owner, Store, StoreError};

use super::{Node, now};
use crate::{NodeError, lock};

/// Folder in the store folder for the shards of files the node read.
const FOLDER: &str = "shared";
/// File in that folder that says when each file was read.
const STATE_FILE: &str = "reads";
/// Folder in that folder for originals of files whose shards are no pieces
/// of their torrent, kept while the node gives back to the swarm.
const ORIGINALS: &str = "originals";
/// Version of the state file.
const VERSION: u64 = 1;

/// One file the node read and shares.
#[derive(Debug, Clone, Copy)]
struct Kept {
  catalog: CatalogId,
  read_at: u64,
  /// Bytes its shards take, with the original while it is kept.
  bytes: u64,
  /// Bytes of the original kept to give back to a swarm; 0 without one.
  original: u64,
  /// Bytes the read took from a BitTorrent swarm.
  taken: u64,
  /// Bytes the node has given the swarm since.
  given: u64,
  /// Bytes the client's counter showed when `given` was last brought up to
  /// date; the counter starts at 0 each time the torrent is opened.
  counted: u64,
}

impl Kept {
  fn owes(&self, percent: u64, seconds: u64) -> bool {
    let owed = u128::from(self.taken) * u128::from(percent) / 100;
    u128::from(self.given) < owed && now() < self.read_at.saturating_add(seconds)
  }
}

type Files = HashMap<ContentId, Kept>;

pub(crate) struct SharedReads {
  store: Arc<Store>,
  folder: PathBuf,
  /// `sharing.cache`: bytes the shared reads may take; 0 keeps none.
  limit: AtomicU64,
  files: Mutex<Files>,
}

fn store_error(e: StoreError) -> NodeError {
  NodeError::Unavailable(e.to_string())
}

/// Bytes the data shards of a file take.
fn kept_size(layout: &LayoutRecord) -> u64 {
  let params = layout.params();
  (0..layout.group_count())
    .filter_map(|group| layout.group_len(group))
    .map(|length| (shard_size(length, params) * params.data()) as u64)
    .sum()
}

impl SharedReads {
  /// Opens what earlier runs kept, within `limit` bytes. Without a
  /// readable state file the node starts over: the shards are copies of
  /// what others hold.
  pub(crate) fn open(store_folder: &Path, limit: u64) -> Result<Self, NodeError> {
    let folder = store_folder.join(FOLDER);
    let state = folder.join(STATE_FILE);
    let files = fs::read(&state).ok().and_then(|bytes| decode(&bytes).ok());
    if (files.is_none() || limit == 0) && folder.exists() {
      fs::remove_dir_all(&folder)?;
    }
    let shared = Self {
      store: Arc::new(Store::open(&folder).map_err(store_error)?),
      folder,
      limit: AtomicU64::new(limit),
      files: Mutex::new(files.unwrap_or_default()),
    };
    shared.drop_strays()?;
    shared.make_room(0, None)?;
    shared.save()?;
    Ok(shared)
  }

  fn limit(&self) -> u64 {
    self.limit.load(Ordering::Relaxed)
  }

  /// Keeps within `limit` bytes from now on, dropping the files read
  /// longest ago that no longer fit.
  pub(super) fn set_limit(&self, limit: u64) -> Result<(), NodeError> {
    self.limit.store(limit, Ordering::Relaxed);
    self.make_room(0, None)?;
    self.save()
  }

  fn files(&self) -> MutexGuard<'_, Files> {
    lock(&self.files)
  }

  /// The store that holds the shards.
  pub(crate) fn store(&self) -> &Arc<Store> {
    &self.store
  }

  fn save(&self) -> Result<(), NodeError> {
    // Upkeep and a changed configuration may save at the same time. The lock
    // covers the write, so the file ends with the latest state.
    let files = self.files();
    let bytes = encode(&files).map_err(|e| NodeError::Unavailable(e.0))?;
    replace_file(&self.folder.join(STATE_FILE), &bytes)?;
    Ok(())
  }

  /// Deletes originals a run that was cut short left without an entry.
  fn drop_strays(&self) -> Result<(), NodeError> {
    let files = self.files();
    let kept: Vec<String> = files
      .iter()
      .filter(|(_, kept)| kept.original > 0)
      .map(|(content, _)| content.to_string())
      .collect();
    let folder = self.folder.join(ORIGINALS);
    fs::create_dir_all(&folder)?;
    for entry in fs::read_dir(folder)? {
      let entry = entry?;
      if !kept.iter().any(|name| entry.file_name() == name.as_str()) {
        fs::remove_file(entry.path())?;
      }
    }
    Ok(())
  }

  fn original_path(&self, content: &ContentId) -> PathBuf {
    self.folder.join(ORIGINALS).join(content.to_string())
  }

  /// Drops the files read longest ago, other than `except`, until `bytes`
  /// more fit.
  fn make_room(&self, bytes: u64, except: Option<ContentId>) -> Result<(), NodeError> {
    let mut files = self.files();
    let mut used: u64 = files.values().map(|kept| kept.bytes).sum();
    while used + bytes > self.limit() {
      let oldest = files
        .iter()
        .filter(|(content, _)| Some(**content) != except)
        .min_by_key(|(_, kept)| kept.read_at)
        .map(|(content, kept)| (*content, *kept));
      let Some((content, kept)) = oldest else {
        break;
      };
      self.release(content, kept.catalog)?;
      files.remove(&content);
      used -= kept.bytes;
    }
    Ok(())
  }

  fn release(&self, content: ContentId, catalog: CatalogId) -> Result<(), NodeError> {
    let _ = fs::remove_file(self.original_path(&content));
    let owner = Owner(catalog.0);
    self.store.release(owner, content).map_err(store_error)?;
    Ok(())
  }

  /// Makes room for the file of `layout` before it is read; whether its
  /// shards are to be kept.
  pub(super) fn begin(&self, catalog: CatalogId, layout: &LayoutRecord) -> bool {
    let content = layout.content_id();
    let bytes = kept_size(layout);
    if bytes > self.limit() || self.files().contains_key(&content) {
      return false;
    }
    let kept = Kept {
      catalog,
      read_at: now(),
      bytes,
      original: 0,
      taken: 0,
      given: 0,
      counted: 0,
    };
    // The entry comes first, so a read that is cut short leaves no shards
    // that nothing accounts for.
    self.make_room(bytes, None).is_ok()
      && self.files().insert(content, kept).is_none()
      && self.save().is_ok()
      && self.store.put_layout(layout).is_ok()
  }

  /// Keeps the data shards of `group`: those among `shards`, and the rest
  /// cut from the group's `bytes`.
  pub(super) fn keep_group(
    &self,
    catalog: CatalogId,
    layout: &LayoutRecord,
    group: usize,
    shards: &[Option<Vec<u8>>],
    bytes: &[u8],
  ) -> Result<(), NodeError> {
    let params = layout.params();
    let size = shard_size(bytes.len() as u64, params);
    for index in 0..params.data() {
      let id = ShardId {
        content_id: layout.content_id(),
        group: group as u32,
        index: index as u16,
      };
      let cut;
      let shard = match shards.get(index) {
        Some(Some(shard)) => shard,
        _ => {
          let start = (index * size).min(bytes.len());
          let mut padded = bytes[start..(start + size).min(bytes.len())].to_vec();
          padded.resize(size, 0);
          cut = padded;
          &cut
        }
      };
      self
        .store
        .put_shard(Owner(catalog.0), id, shard)
        .map_err(store_error)?;
    }
    Ok(())
  }

  /// Ends a read begun with [`SharedReads::begin`], which took `taken` bytes
  /// from a BitTorrent swarm. Only a file read `whole` stays.
  pub(super) fn finish(
    &self,
    catalog: CatalogId,
    layout: &LayoutRecord,
    whole: bool,
    taken: u64,
  ) -> Result<(), NodeError> {
    let content = layout.content_id();
    if !whole {
      self.release(content, catalog)?;
      self.files().remove(&content);
    } else if let Some(kept) = self.files().get_mut(&content) {
      kept.taken = taken;
    }
    self.save()
  }

  /// Keeps a copy of the original at `file` when the node owes a swarm and
  /// the shards it keeps are no pieces of the torrent: the shards of a
  /// compressed file, or of one smaller than a full group.
  pub(super) fn keep_original(&self, layout: &LayoutRecord, file: &Path) -> Result<(), NodeError> {
    let content = layout.content_id();
    let full_group = (layout.params().data() * PIECE_LEN) as u64;
    let pieces = matches!(layout.codec(), Codec::None) && layout.stored_len() >= full_group;
    let length = layout.original_len();
    let owes = |kept: &Kept| kept.taken > 0 && kept.bytes + length <= self.limit();
    if pieces || !self.files().get(&content).is_some_and(owes) {
      return Ok(());
    }
    self.make_room(length, Some(content))?;
    fs::copy(file, self.original_path(&content))?;
    if let Some(kept) = self.files().get_mut(&content) {
      kept.original = length;
      kept.bytes += length;
    }
    self.save()
  }

  /// The original of `content`, while it is kept.
  pub(super) fn original(&self, content: &ContentId) -> Option<PathBuf> {
    let kept = self.files().get(content).copied()?;
    (kept.original > 0).then(|| self.original_path(content))
  }

  /// Drops the originals of `catalog` the node owes no swarm any more.
  fn drop_paid(&self, catalog: CatalogId, percent: u64, seconds: u64) {
    for (content, kept) in self.files().iter_mut() {
      // A file the client still has open may stay until it stops seeding.
      if kept.catalog == catalog
        && kept.original > 0
        && !kept.owes(percent, seconds)
        && fs::remove_file(self.original_path(content)).is_ok()
      {
        kept.bytes -= kept.original;
        kept.original = 0;
      }
    }
  }

  /// Keeps of `catalog` only the files `stays` accepts.
  fn retain(
    &self,
    catalog: CatalogId,
    stays: impl Fn(&ContentId) -> bool,
  ) -> Result<(), NodeError> {
    let mut files = self.files();
    let of_catalog = |kept: &Kept| kept.catalog == catalog;
    let gone: Vec<ContentId> = files
      .iter()
      .filter(|(content, kept)| of_catalog(kept) && !stays(content))
      .map(|(content, _)| *content)
      .collect();
    for content in gone {
      self.release(content, catalog)?;
      files.remove(&content);
    }
    Ok(())
  }

  fn catalogs(&self) -> HashMap<CatalogId, usize> {
    let mut catalogs = HashMap::new();
    for kept in self.files().values() {
      *catalogs.entry(kept.catalog).or_default() += 1;
    }
    catalogs
  }

  /// Whether the node still owes the swarm of `content`: it has given less
  /// than `percent` of what it took, and `seconds` since the read are not
  /// over.
  pub(super) fn owes(&self, content: &ContentId, percent: u64, seconds: u64) -> bool {
    let files = self.files();
    files
      .get(content)
      .is_some_and(|kept| kept.owes(percent, seconds))
  }

  /// Adds what the client's counter for the torrent of `content` gained.
  pub(super) fn gave(&self, content: &ContentId, counter: u64) {
    if let Some(kept) = self.files().get_mut(content) {
      kept.given += if counter >= kept.counted {
        counter - kept.counted
      } else {
        counter
      };
      kept.counted = counter;
    }
  }
}

fn encode(files: &Files) -> Result<Vec<u8>, CborError> {
  let files = files
    .iter()
    .map(|(content, kept)| {
      MapBuilder::new()
        .bytes("content", &content.0)
        .bytes("catalog", &kept.catalog.0)
        .uint("read_at", kept.read_at)
        .uint("bytes", kept.bytes)
        .uint("original", kept.original)
        .uint("taken", kept.taken)
        .uint("given", kept.given)
        .build()
    })
    .collect();
  let map = MapBuilder::new()
    .uint("version", VERSION)
    .value("files", ciborium::Value::Array(files));
  canonical_bytes(map.build())
}

fn decode(bytes: &[u8]) -> Result<Files, CborError> {
  let mut fields = Fields::new(decode_canonical(bytes)?)?;
  if fields.uint("version")? != VERSION {
    return Err(CborError("another version".into()));
  }
  let files = fields.array("files")?.into_iter();
  files
    .map(|file| {
      let mut file = Fields::new(file)?;
      let kept = Kept {
        catalog: CatalogId(file.hash("catalog")?),
        read_at: file.uint("read_at")?,
        bytes: file.uint("bytes")?,
        original: file.uint("original")?,
        taken: file.uint("taken")?,
        given: file.uint("given")?,
        counted: 0,
      };
      Ok((ContentId(file.hash("content")?), kept))
    })
    .collect()
}

impl Node {
  /// Shard `id` from what the node shares of its reads.
  pub(super) fn read_shard(&self, id: ShardId) -> Option<Vec<u8>> {
    self.reads.store.get_shard(id).ok().flatten()
  }

  /// Where the node keeps the file of `record` after reading it; `None`
  /// when it keeps it whole already or may not share it.
  pub(super) fn sharing(
    &self,
    catalog: CatalogId,
    record: &Record,
  ) -> Result<Option<&SharedReads>, NodeError> {
    let shared = &self.reads;
    let whole = self
      .store
      .whole_file_path(record.content_id)
      .map_err(store_error)?
      .is_some();
    let shares = !whole
      && !self.blocklist.contains(&record.content_id)
      && self.config().enabled("sharing.reads", catalog)?
      && self.config().allows(catalog, &record.license)?;
    Ok(shares.then_some(shared))
  }

  /// Drops shared reads that catalogs no longer list, that are blocked or
  /// that the options no longer let the node share, and announces the node
  /// for the others.
  pub(super) async fn share_reads(&self) -> Result<(), NodeError> {
    let shared = &self.reads;
    let followed = self.held()?;
    for (catalog, _) in shared.catalogs() {
      let mut listed = BTreeSet::new();
      if followed.contains(&catalog)
        && self.config().enabled("sharing.reads", catalog)?
        && let Some(head) = self.catalogs.head(&catalog)?
        && head.verify()?.0.header.kind == CatalogKind::Content
        && let Some((_, view)) = self.catalogs.view::<Record>(&catalog)?
      {
        for (_, visible) in view.iter() {
          let record = &visible.entry;
          if self.config().allows(catalog, &record.license)?
            && !self.blocklist.contains(&record.content_id)
          {
            listed.insert(record.content_id.0);
          }
        }
      }
      let (percent, seconds) = self.config().gives_back(catalog)?;
      shared.drop_paid(catalog, percent, seconds);
      shared.retain(catalog, |content| listed.contains(&content.0))?;
    }
    self.announce_reads().await?;
    shared.save()
  }

  /// Announces the node for the catalogs whose files it read and shares
  /// where it gives them no space.
  pub(super) async fn announce_reads(&self) -> Result<(), NodeError> {
    for (catalog, _) in self.reads.catalogs() {
      if self.space(catalog)? == 0 {
        let dht = self.network.dht();
        // The next round announces again when no DHT node took the record.
        let _ = dht.announce_holder(catalog.0, 0, None, None).await;
      }
    }
    Ok(())
  }
}

/// The shards of `content` in `store`, as peers are told of them.
pub(crate) fn claims(store: &Store, content: ContentId) -> io::Result<Vec<(u32, u16)>> {
  let shards = store.shards_of(content).map_err(io::Error::other)?;
  Ok(shards.into_iter().map(|id| (id.group, id.index)).collect())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_state_is_saved_from_several_threads_at_once() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let shared = SharedReads::open(folder.path(), 1 << 20)?;
    std::thread::scope(|scope| {
      let savers: Vec<_> = (0..4)
        .map(|_| scope.spawn(|| (0..100).try_for_each(|_| shared.save())))
        .collect();
      savers.into_iter().try_for_each(|saver| {
        saver
          .join()
          .map_err(|_| "a saver panicked")?
          .map_err(|e| e.to_string())
      })
    })?;
    Ok(())
  }
}
