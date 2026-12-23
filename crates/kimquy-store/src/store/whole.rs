//! Whole files: ordinary files that also serve their shards, either kept
//! under `files/` or linked where they are, such as a publish folder.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use kimquy_content::{
  Codec, CodecChoice, CompressionOptions, ContentId, FrameTable, compress_stored_frame,
  prepare_stored_stream, read_stored_range, temporary_in,
};
use kimquy_erasure::{GroupEncoder, LayoutRecord, ShardId, shard_size};
use redb::{ReadableDatabase, ReadableTable};

use super::{BLOBS, LINKED, Owner};
use super::{
  FRAMES, OWNERS, SHARDS, Store, StoreError, WHOLE, WholeEntry, content_range, decrement, hex,
  remove_if_present,
};

impl Store {
  /// Keeps a whole copy of a file at `files/<path>` on behalf of `owner`,
  /// copied from `source`, and drops the shards of it the store held: the
  /// whole file serves them from then on. When something else has the path,
  /// the copy gets a name with the start of its ContentID. The store must hold the file's
  /// layout, and `source` must hash to its ContentID.
  pub fn pin_whole_file(
    &self,
    owner: Owner,
    content: ContentId,
    source: &Path,
    path: &Path,
  ) -> Result<PathBuf, StoreError> {
    self.keep_whole(owner, content, path, |tmp| copy_hashing(source, tmp))
  }

  /// Keeps a file as [`Store::pin_whole_file`] does, without a second copy
  /// where the drive allows it: `source` and the store's file are then one,
  /// so whoever calls this removes `source` and never writes to it again.
  pub fn adopt_whole_file(
    &self,
    owner: Owner,
    content: ContentId,
    source: &Path,
    path: &Path,
  ) -> Result<PathBuf, StoreError> {
    self.keep_whole(owner, content, path, |tmp| {
      if fs::hard_link(source, tmp).is_ok() {
        Ok(ContentId::of_file(tmp)?)
      } else {
        copy_hashing(source, tmp)
      }
    })
  }

  /// Keeps the file that `bring` puts at the path it is given.
  fn keep_whole(
    &self,
    owner: Owner,
    content: ContentId,
    path: &Path,
    bring: impl FnOnce(&Path) -> Result<ContentId, StoreError>,
  ) -> Result<PathBuf, StoreError> {
    let relative = safe_relative(path)?;
    let layout = self.layout(content)?.ok_or(StoreError::NoLayout(content))?;
    let scratch = self.root.join("tmp");
    fs::create_dir_all(&scratch)?;
    let tmp = temporary_in(&scratch);
    let kept = self.keep_brought(owner, &layout, bring, &tmp, &relative);
    if kept.is_err() {
      remove_if_present(&tmp)?;
    }
    kept
  }

  /// Has `bring` put the file at `tmp`, checks it and gives it its place.
  fn keep_brought(
    &self,
    owner: Owner,
    layout: &LayoutRecord,
    bring: impl FnOnce(&Path) -> Result<ContentId, StoreError>,
    tmp: &Path,
    relative: &Path,
  ) -> Result<PathBuf, StoreError> {
    let content = layout.content_id();
    if bring(tmp)? != content {
      return Err(StoreError::WholeFileMismatch(content));
    }
    let frames = frame_table(tmp, layout, &tmp.with_extension("kimquy-frames"))?;
    let _changing = self.changing();
    let relative = self.place_for(content, relative)?;
    let dest = self.root.join("files").join(&relative);
    fs::rename(tmp, &dest)?;
    self.record_whole(
      owner,
      content,
      Kept::InStore(&relative),
      &dest,
      frames.as_ref(),
    )?;
    Ok(dest)
  }

  /// Where under `files/` the copy of `content` goes that asks for `wanted`:
  /// the place it has, or the first free one of `wanted`, the same name with
  /// the start of the ContentID, and a folder of its own.
  fn place_for(&self, content: ContentId, wanted: &Path) -> Result<PathBuf, StoreError> {
    let txn = self.db.begin_read()?;
    if let Some(kept) = txn.open_table(WHOLE)?.get(content.0)? {
      return Ok(PathBuf::from(kept.value().0));
    }
    let id = hex(&content.0);
    let name = wanted.file_name().unwrap_or_default();
    let stem = wanted.file_stem().unwrap_or_default().to_string_lossy();
    let mut marked = PathBuf::from(format!("{stem} ({})", &id[..8]));
    if let Some(extension) = wanted.extension() {
      marked.as_mut_os_string().push(".");
      marked.as_mut_os_string().push(extension);
    }
    let files = self.root.join("files");
    [
      wanted.to_path_buf(),
      wanted.with_file_name(marked),
      Path::new(&id).join(name),
    ]
    .into_iter()
    .find(|place| {
      let place = files.join(place);
      // Another file may have the name of a folder on the way.
      place
        .parent()
        .is_some_and(|dir| fs::create_dir_all(dir).is_ok())
        && fs::symlink_metadata(&place).is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
    })
    .ok_or_else(|| StoreError::UnsafePath(wanted.display().to_string()))
  }

  /// Forgets a whole file of the store that changed since it was checked,
  /// and leaves the file, which someone may have edited. Returns whether it
  /// did.
  pub(super) fn forget_changed_whole(&self, content: ContentId) -> Result<bool, StoreError> {
    self.forget_whole(content, |entry| Ok(!entry.is_unchanged()))
  }

  /// Forgets a whole file of the store that gave a wrong shard, unless it
  /// still hashes to its ContentID.
  pub(super) fn forget_damaged_whole(&self, content: ContentId) -> Result<bool, StoreError> {
    let intact = || self.intact.lock().unwrap_or_else(|e| e.into_inner());
    if intact().contains(&content) {
      return Ok(false);
    }
    self.forget_whole(content, |entry| {
      let damaged = !entry.is_unchanged() || ContentId::of_file(&entry.path)? != content;
      if !damaged {
        intact().insert(content);
      }
      Ok(damaged)
    })
  }

  fn forget_whole(
    &self,
    content: ContentId,
    is_bad: impl FnOnce(&WholeEntry) -> Result<bool, StoreError>,
  ) -> Result<bool, StoreError> {
    let entry = {
      let txn = self.db.begin_read()?;
      let table = txn.open_table(WHOLE)?;
      let Some(row) = table.get(content.0)? else {
        return Ok(false);
      };
      self.in_store(row.value())
    };
    if !is_bad(&entry)? {
      return Ok(false);
    }
    let _changing = self.changing();
    let txn = self.db.begin_write()?;
    {
      let mut table = txn.open_table(WHOLE)?;
      let same = table
        .get(content.0)?
        .is_some_and(|row| self.in_store(row.value()) == entry);
      // Another copy may have taken its place meanwhile.
      if !same {
        return Ok(false);
      }
      table.remove(content.0)?;
      txn.open_table(FRAMES)?.remove(content.0)?;
    }
    txn.commit()?;
    Ok(true)
  }

  /// Serves a file whole from `original` where it is, on behalf of `owner`,
  /// and drops the shards of it the store held. The store reads a linked
  /// file but never moves or deletes it; one that changes stops serving
  /// until it is linked again. The store must hold the file's layout, and
  /// `original` must hash to its ContentID while it is read.
  pub fn link_whole_file(
    &self,
    owner: Owner,
    content: ContentId,
    original: &Path,
  ) -> Result<(), StoreError> {
    let layout = self.layout(content)?.ok_or(StoreError::NoLayout(content))?;
    let original = fs::canonicalize(original)?;
    let before = stamp(&original)?;
    if ContentId::of_file(&original)? != content || stamp(&original)? != before {
      return Err(StoreError::WholeFileMismatch(content));
    }
    let scratch = self.root.join("tmp");
    fs::create_dir_all(&scratch)?;
    let frames = frame_table(&original, &layout, &temporary_in(&scratch))?;
    let _changing = self.changing();
    self.record_whole(owner, content, Kept::Linked, &original, frames.as_ref())
  }

  /// Goes on serving linked files after the file or folder `from` moved to
  /// `to`. A file that is not at its new place as it was stays linked where it
  /// was, and stops serving.
  pub fn move_links(&self, from: &Path, to: &Path) -> Result<(), StoreError> {
    let _changing = self.changing();
    let mut moved = Vec::new();
    for link in self.linked_files()? {
      let Ok(rest) = link.path.strip_prefix(from) else {
        continue;
      };
      let path = if rest.as_os_str().is_empty() {
        to.to_path_buf()
      } else {
        to.join(rest)
      };
      if stamp(&path).is_ok_and(|now| now == (link.size, link.mtime)) {
        moved.push(LinkedFile { path, ..link });
      }
    }
    let txn = self.db.begin_write()?;
    {
      let mut table = txn.open_table(LINKED)?;
      for link in moved {
        let path = link
          .path
          .to_str()
          .ok_or_else(|| StoreError::UnsafePath(link.path.display().to_string()))?;
        table.insert(link.content.0, (path, link.size, link.mtime))?;
      }
    }
    txn.commit()?;
    Ok(())
  }

  /// Every linked whole file, with the size and modification time it had
  /// when it was linked.
  pub fn linked_files(&self) -> Result<Vec<LinkedFile>, StoreError> {
    let txn = self.db.begin_read()?;
    let table = txn.open_table(LINKED)?;
    let mut linked = Vec::new();
    for entry in table.iter()? {
      let (content, value) = entry?;
      let (path, size, mtime) = value.value();
      linked.push(LinkedFile {
        content: ContentId(content.value()),
        path: PathBuf::from(path),
        size,
        mtime,
      });
    }
    Ok(linked)
  }

  /// Indexes a whole file already in place and drops the shards it replaces.
  pub(super) fn record_whole(
    &self,
    owner: Owner,
    content: ContentId,
    kept: Kept<'_>,
    dest: &Path,
    frames: Option<&FrameTable>,
  ) -> Result<(), StoreError> {
    let (size, mtime) = stamp(dest)?;
    let (table, path) = match kept {
      Kept::InStore(relative) => (WHOLE, relative),
      Kept::Linked => (LINKED, dest),
    };
    let path = path
      .to_str()
      .ok_or_else(|| StoreError::UnsafePath(path.display().to_string()))?;
    let txn = self.db.begin_write()?;
    let mut released = Vec::new();
    {
      txn
        .open_table(table)?
        .insert(content.0, (path, size, mtime))?;
      if let Some(frames) = frames {
        txn
          .open_table(FRAMES)?
          .insert(content.0, frames.to_bytes().as_slice())?;
      }
      txn.open_table(OWNERS)?.insert((content.0, owner.0), ())?;
      let mut shards = txn.open_table(SHARDS)?;
      let mut blobs = txn.open_table(BLOBS)?;
      let hashes: Vec<_> = shards
        .extract_if(content_range(content), |_, _| true)?
        .map(|e| e.map(|(_, v)| v.value()))
        .collect::<Result<_, _>>()?;
      for hash in hashes {
        released.extend(decrement(&txn, &mut blobs, hash)?);
      }
    }
    txn.commit()?;
    for hash in released {
      self.remove_blob_file(Some(hash))?;
    }
    self.write_owners(content)
  }

  /// The path of a file's whole copy, if the store keeps one.
  pub fn whole_file_path(&self, content: ContentId) -> Result<Option<PathBuf>, StoreError> {
    Ok(self.whole_entry(content)?.map(|e| e.path))
  }

  /// Opens a file's whole copy, if the store keeps one that is unchanged
  /// since it was checked.
  pub fn open_whole_file(&self, content: ContentId) -> Result<Option<File>, StoreError> {
    let Some(entry) = self.whole_entry(content)? else {
      return Ok(None);
    };
    if !entry.is_unchanged() {
      return Ok(None);
    }
    Ok(File::open(&entry.path).ok())
  }

  /// Computes shard `id` from a whole file. A file whose size or modification
  /// time changed, or whose bytes no longer give the layout's shard, is corrupt.
  pub(super) fn shard_from_whole(
    &self,
    id: ShardId,
    entry: &WholeEntry,
  ) -> Result<Vec<u8>, StoreError> {
    let corrupt = || StoreError::Corrupt(id);
    if !entry.is_unchanged() {
      return Err(corrupt());
    }
    let layout = self
      .layout(id.content_id)?
      .ok_or(StoreError::NoLayout(id.content_id))?;
    let expected = *layout
      .shard_hash(id.group as usize, usize::from(id.index))
      .ok_or_else(corrupt)?;
    let shape = layout.shape();
    let range = shape.group_range(id.group as usize).ok_or_else(corrupt)?;
    let group_size = usize::try_from(shape.group_size()).unwrap_or(usize::MAX);
    let frames = self.frames(id.content_id)?;
    let (path, codec) = (&entry.path, layout.codec());
    let read = |range| {
      read_stored_range(path, codec, frames.as_ref(), range, |numbers| {
        self
          .compressed
          .get(id.content_id, numbers, group_size, |number| {
            compress_stored_frame(path, codec, frames.as_ref(), number)
          })
      })
    };
    let index = usize::from(id.index);
    let shard = if index < layout.params().data() {
      // A data shard is a slice of the group, so the rest of it is not read.
      let size = shard_size(range.end - range.start, layout.params());
      let start = range.end.min(range.start + (index * size) as u64);
      let mut shard = read(start..range.end.min(start + size as u64))?;
      shard.resize(size, 0);
      shard
    } else {
      let mut parity = None;
      GroupEncoder::new(layout.params()).encode(&read(range)?, |at, bytes| {
        if at == index {
          parity = Some(bytes.to_vec());
        }
        Ok(())
      })?;
      parity.ok_or_else(corrupt)?
    };
    if blake3::hash(&shard).as_bytes() != &expected {
      self.compressed.forget(id.content_id);
      return Err(corrupt());
    }
    Ok(shard)
  }

  fn frames(&self, content: ContentId) -> Result<Option<FrameTable>, StoreError> {
    let txn = self.db.begin_read()?;
    let table = txn.open_table(FRAMES)?;
    Ok(
      table
        .get(content.0)?
        .and_then(|v| FrameTable::from_bytes(v.value())),
    )
  }
}

/// Builds the frame table of a whole file's compressed stored stream by
/// compressing it again, and checks that the result is the stream its layout
/// describes. Returns `None` for a file stored without compression.
/// The compressed stream goes to `scratch` while the table is built.
pub(super) fn frame_table(
  original: &Path,
  layout: &LayoutRecord,
  scratch: &Path,
) -> Result<Option<FrameTable>, StoreError> {
  let Codec::ZstdSeekable { level, .. } = layout.codec() else {
    return Ok(None);
  };
  let compressed = scratch.to_path_buf();
  let options = CompressionOptions {
    choice: CodecChoice::Zstd,
    level: *level,
    ..Default::default()
  };
  let result = prepare_stored_stream(original, &compressed, &options)
    .map_err(StoreError::from)
    .and_then(|stream| {
      if stream.len != layout.stored_len() || stream.codec != *layout.codec() {
        return Err(StoreError::WholeFileMismatch(layout.content_id()));
      }
      Ok(FrameTable::from_stored_stream(&compressed)?)
    });
  remove_if_present(&compressed)?;
  result.map(Some)
}

impl WholeEntry {
  /// Whether the file has the size and modification time it had when it was
  /// checked.
  pub(super) fn is_unchanged(&self) -> bool {
    stamp(&self.path).ok() == Some((self.size, self.mtime))
  }
}

/// Where a whole file is kept.
pub(super) enum Kept<'a> {
  /// Under `files/`, at this relative path; the store deletes it on release.
  InStore(&'a Path),
  /// Where it is, outside the store; the store only reads it.
  Linked,
}

/// A whole file the store serves where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedFile {
  /// The file's ContentID.
  pub content: ContentId,
  /// Its absolute path.
  pub path: PathBuf,
  /// Its size when it was linked.
  pub size: u64,
  /// Its modification time when it was linked, in nanoseconds since the Unix epoch.
  pub mtime: u64,
}

/// Accepts only a relative path made of ordinary names, so a catalog record
/// cannot place a file outside the `files` folder.
pub(super) fn safe_relative(path: &Path) -> Result<PathBuf, StoreError> {
  let unsafe_path = || StoreError::UnsafePath(path.display().to_string());
  let mut clean = PathBuf::new();
  for component in path.components() {
    match component {
      Component::Normal(name) => clean.push(name),
      _ => return Err(unsafe_path()),
    }
  }
  if clean.as_os_str().is_empty() {
    return Err(unsafe_path());
  }
  Ok(clean)
}

/// Size and modification time in nanoseconds of a file.
pub(super) fn stamp(path: &Path) -> io::Result<(u64, u64)> {
  let meta = fs::metadata(path)?;
  let mtime = meta
    .modified()?
    .duration_since(UNIX_EPOCH)
    .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX));
  Ok((meta.len(), mtime))
}

fn copy_hashing(source: &Path, dest: &Path) -> Result<ContentId, StoreError> {
  let mut input = File::open(source)?;
  let mut output = io::BufWriter::new(File::create(dest)?);
  let mut hasher = blake3::Hasher::new();
  let mut buf = vec![0u8; 1 << 20];
  loop {
    let n = input.read(&mut buf)?;
    if n == 0 {
      break;
    }
    hasher.update(&buf[..n]);
    output.write_all(&buf[..n])?;
  }
  output.flush()?;
  Ok(ContentId(*hasher.finalize().as_bytes()))
}
