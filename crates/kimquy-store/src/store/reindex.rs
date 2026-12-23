//! Rebuilding the index from the store folder, like a BitTorrent recheck.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use redb::ReadableTable;

use kimquy_content::{ContentId, HASH_LEN, TEMPORARY_EXTENSION};
use kimquy_erasure::LayoutRecord;

use super::pack::{ENTRY_HEADER, PackLocation, Packs};
use super::whole::{frame_table, safe_relative};
use super::{
  BLOBS, FRAMES, Hash, LAYOUTS, LINKED, OWNERS, Owner, PACK_DEAD, PACKED, SHARDS, Store,
  StoreError, WHOLE, create_tables, hex, remove_if_present,
};

/// What a rebuild of the index found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReindexReport {
  /// Layout records indexed.
  pub layouts: usize,
  /// Shards found and indexed.
  pub shards: usize,
  /// Shards that layouts list but the folder lacks; self-healing replaces them.
  pub missing_shards: usize,
  /// Whole files found and indexed.
  pub whole_files: usize,
  /// Shard files whose bytes do not match their name, and those that no
  /// layout lists, which were removed.
  pub removed: usize,
  /// Layout records skipped because the store holds another layout for the
  /// same ContentID, or because they cannot be read. While there are any,
  /// nothing is removed: what looks unlisted may belong to one of them.
  pub skipped_layouts: usize,
  /// Files that could not be read, which stay where they are.
  pub unreadable: usize,
  /// Files with a layout but no owner list.
  pub unowned: Vec<ContentId>,
}

impl Store {
  /// Rebuilds the index from the store folder. It hashes every shard file,
  /// pack entry and whole file, and indexes those that match a layout record.
  /// The store takes nothing in and drops nothing until it is done. Whole
  /// files are never removed.
  pub fn reindex(&self) -> Result<ReindexReport, StoreError> {
    let _changing = self.changing();
    let mut report = ReindexReport::default();
    self.cache().clear();
    self.shapes().clear();
    let layouts = self.read_layouts(&mut report)?;
    let owners = self.read_owners(&layouts)?;
    let files = self.scan_shard_files(&mut report)?;
    let packed = self.scan_packs()?;
    let wholes = self.scan_whole_files(&layouts, &mut report)?;

    let txn = self.db.begin_write()?;
    txn.delete_table(SHARDS)?;
    txn.delete_table(BLOBS)?;
    txn.delete_table(PACKED)?;
    txn.delete_table(PACK_DEAD)?;
    txn.delete_table(LAYOUTS)?;
    txn.delete_table(OWNERS)?;
    txn.delete_table(WHOLE)?;
    create_tables(&txn)?;
    let mut referenced = HashSet::new();
    let mut live_pack_bytes: HashMap<u32, u64> = HashMap::new();
    {
      let mut layout_table = txn.open_table(LAYOUTS)?;
      let mut owner_table = txn.open_table(OWNERS)?;
      let mut shards = txn.open_table(SHARDS)?;
      let mut blobs = txn.open_table(BLOBS)?;
      let mut packed_table = txn.open_table(PACKED)?;
      let mut whole_table = txn.open_table(WHOLE)?;
      let mut frames_table = txn.open_table(FRAMES)?;
      let linked = txn.open_table(LINKED)?;
      let linked: HashSet<Hash> = linked
        .iter()?
        .map(|entry| entry.map(|(content, _)| content.value()))
        .collect::<Result<_, _>>()?;
      frames_table.retain(|content, _| linked.contains(&content))?;
      for (content, (id, layout)) in &layouts {
        layout_table.insert(content.0, *id)?;
        report.layouts += 1;
        let content_owners = owners.get(content).cloned().unwrap_or_default();
        if content_owners.is_empty() {
          report.unowned.push(*content);
        }
        for owner in content_owners {
          owner_table.insert((content.0, owner.0), ())?;
        }
        if let Some(whole) = wholes.get(content) {
          let relative = whole.relative.to_string_lossy();
          whole_table.insert(content.0, (relative.as_ref(), whole.size, whole.mtime))?;
          if let Some(frames) = &whole.frames {
            frames_table.insert(content.0, frames.as_slice())?;
          }
          report.whole_files += 1;
          continue;
        }
        if linked.contains(&content.0) {
          continue;
        }
        let total = layout.params().total();
        for group in 0..layout.group_count() {
          for index in 0..total {
            let Some(hash) = layout.shard_hash(group, index).copied() else {
              continue;
            };
            let location = packed.get(&hash).copied();
            if location.is_none() && !files.contains(&hash) {
              report.missing_shards += 1;
              continue;
            }
            shards.insert((content.0, group as u32, index as u16), hash)?;
            let count = blobs.get(hash)?.map_or(0, |v| v.value());
            blobs.insert(hash, count + 1)?;
            if let (Some(location), 0) = (location, count) {
              packed_table.insert(hash, location)?;
              *live_pack_bytes.entry(location.0).or_default() +=
                ENTRY_HEADER + u64::from(location.2);
            }
            referenced.insert(hash);
            report.shards += 1;
          }
        }
      }
      let packs = self.lock_packs();
      let mut dead = txn.open_table(PACK_DEAD)?;
      for number in Packs::numbers(&self.root.join("packs"))? {
        let size = packs.size(number);
        let live = live_pack_bytes.get(&number).copied().unwrap_or(0);
        if size > live {
          dead.insert(number, size - live)?;
        }
      }
    }
    txn.commit()?;

    if report.skipped_layouts == 0 {
      for hash in files.difference(&referenced) {
        remove_if_present(&self.blob_path(hash))?;
        report.removed += 1;
      }
    }
    for (content, (_, layout)) in layouts {
      self.cache().insert(content, layout.into());
    }
    Ok(report)
  }

  /// Layout records by ContentID; for a ContentID with several, the one whose
  /// LayoutID sorts first, so a rebuild always picks the same.
  fn read_layouts(
    &self,
    report: &mut ReindexReport,
  ) -> Result<HashMap<ContentId, (Hash, LayoutRecord)>, StoreError> {
    let mut layouts: HashMap<ContentId, (Hash, LayoutRecord)> = HashMap::new();
    let mut paths: Vec<PathBuf> = list_files(&self.root.join("layouts"))?;
    paths.sort();
    for path in paths {
      let Ok(bytes) = fs::read(&path) else {
        report.skipped_layouts += 1;
        continue;
      };
      let id = *blake3::hash(&bytes).as_bytes();
      let named = path
        .file_name()
        .is_some_and(|n| n.to_string_lossy() == hex(&id));
      let Ok(layout) = LayoutRecord::decode(&bytes) else {
        report.skipped_layouts += 1;
        continue;
      };
      if !named || layouts.contains_key(&layout.content_id()) {
        report.skipped_layouts += 1;
        continue;
      }
      layouts.insert(layout.content_id(), (id, layout));
    }
    Ok(layouts)
  }

  fn read_owners(
    &self,
    layouts: &HashMap<ContentId, (Hash, LayoutRecord)>,
  ) -> Result<HashMap<ContentId, Vec<Owner>>, StoreError> {
    let mut owners = HashMap::new();
    for content in layouts.keys() {
      let Ok(text) = fs::read_to_string(self.owners_path(*content)) else {
        continue;
      };
      let list: Vec<Owner> = text.lines().filter_map(parse_hash).map(Owner).collect();
      owners.insert(*content, list);
    }
    Ok(owners)
  }

  /// Hashes of the shard files whose bytes match their name. A file that does
  /// not match is removed, and one that cannot be read stays.
  fn scan_shard_files(&self, report: &mut ReindexReport) -> Result<HashSet<Hash>, StoreError> {
    let mut found = HashSet::new();
    for path in walk(&self.root.join("shards"))? {
      let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
      let Ok(bytes) = fs::read(&path) else {
        report.unreadable += 1;
        continue;
      };
      match parse_hash(&name).filter(|hash| blake3::hash(&bytes).as_bytes() == hash) {
        Some(hash) => {
          found.insert(hash);
        }
        None => {
          remove_if_present(&path)?;
          report.removed += 1;
        }
      }
    }
    Ok(found)
  }

  /// Valid pack entries by hash; a later entry of the same hash wins.
  fn scan_packs(&self) -> Result<HashMap<Hash, PackLocation>, StoreError> {
    let packs = self.lock_packs();
    let mut numbers = Packs::numbers(&self.root.join("packs"))?;
    numbers.sort_unstable();
    let mut found = HashMap::new();
    for number in numbers {
      found.extend(packs.scan(number)?);
    }
    Ok(found)
  }

  /// Every file under `files/`, by the ContentID it hashes to.
  fn scan_whole_files(
    &self,
    layouts: &HashMap<ContentId, (Hash, LayoutRecord)>,
    report: &mut ReindexReport,
  ) -> Result<HashMap<ContentId, FoundWhole>, StoreError> {
    let base = self.root.join("files");
    let mut found = HashMap::new();
    for path in walk(&base)? {
      let Ok(relative) = path.strip_prefix(&base).map(Path::to_path_buf) else {
        continue;
      };
      let temporary = path
        .extension()
        .is_some_and(|e| e == TEMPORARY_EXTENSION || e == "kimquy-frames");
      if temporary || safe_relative(&relative).is_err() {
        continue;
      }
      let Ok(content) = ContentId::of_file(&path) else {
        report.unreadable += 1;
        continue;
      };
      let frames = match layouts.get(&content) {
        Some((_, layout)) => {
          match frame_table(&path, layout, &path.with_extension("kimquy-frames")) {
            Ok(frames) => frames.map(|f| f.to_bytes()),
            Err(StoreError::WholeFileMismatch(_)) => continue,
            Err(e) => return Err(e),
          }
        }
        None => None,
      };
      let (size, mtime) = super::whole::stamp(&path)?;
      found.insert(
        content,
        FoundWhole {
          relative,
          size,
          mtime,
          frames,
        },
      );
    }
    Ok(found)
  }
}

struct FoundWhole {
  relative: PathBuf,
  size: u64,
  mtime: u64,
  frames: Option<Vec<u8>>,
}

fn parse_hash(text: &str) -> Option<Hash> {
  let hash = blake3::Hash::from_hex(text.trim()).ok()?;
  let bytes: [u8; HASH_LEN] = *hash.as_bytes();
  Some(bytes)
}

fn list_files(dir: &Path) -> Result<Vec<PathBuf>, StoreError> {
  let mut files = Vec::new();
  for entry in fs::read_dir(dir)? {
    let entry = entry?;
    if entry.file_type()?.is_file() {
      files.push(entry.path());
    }
  }
  Ok(files)
}

/// Every regular file under `dir`, without following symbolic links.
fn walk(dir: &Path) -> Result<Vec<PathBuf>, StoreError> {
  let mut files = Vec::new();
  let mut pending = vec![dir.to_path_buf()];
  while let Some(dir) = pending.pop() {
    for entry in fs::read_dir(&dir)? {
      let entry = entry?;
      let kind = entry.file_type()?;
      if kind.is_dir() {
        pending.push(entry.path());
      } else if kind.is_file() {
        files.push(entry.path());
      }
    }
  }
  Ok(files)
}
