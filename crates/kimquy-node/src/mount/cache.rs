//! The cache of groups a mount has read: bounded, on disk, and checked on
//! every read.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use kimquy_content::{ContentId, HASH_LEN};

use crate::lock;

/// Groups of stored streams in files named `<ContentID>-<group>`, each a
/// BLAKE3 hash and the bytes it covers.
pub(super) struct GroupCache {
  folder: PathBuf,
  /// `cache.mount_size`.
  limit: u64,
  changing: Mutex<()>,
}

impl GroupCache {
  pub(super) fn new(folder: &Path, limit: u64) -> Self {
    Self {
      folder: folder.to_path_buf(),
      limit,
      changing: Mutex::new(()),
    }
  }

  fn path(&self, content: ContentId, group: usize) -> PathBuf {
    self.folder.join(format!("{content}-{group}"))
  }

  pub(super) fn get(&self, content: ContentId, group: usize) -> Option<Vec<u8>> {
    let path = self.path(content, group);
    let mut bytes = fs::read(&path).ok()?;
    let sound = bytes
      .split_at_checked(HASH_LEN)
      .is_some_and(|(hash, rest)| blake3::hash(rest).as_bytes() == hash);
    if !sound {
      let _ = fs::remove_file(path);
      return None;
    }
    // The modification time orders the groups by last use.
    if let Ok(file) = fs::File::options().write(true).open(&path) {
      let _ = file.set_modified(SystemTime::now());
    }
    bytes.drain(..HASH_LEN);
    Some(bytes)
  }

  /// Keeps a group, dropping those used longest ago to stay within the limit.
  pub(super) fn put(&self, content: ContentId, group: usize, bytes: &[u8]) -> io::Result<()> {
    let length = (HASH_LEN + bytes.len()) as u64;
    if length > self.limit {
      return Ok(());
    }
    let _changing = lock(&self.changing);
    fs::create_dir_all(&self.folder)?;
    let mut kept: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    for entry in fs::read_dir(&self.folder)?.flatten() {
      if let Ok(meta) = entry.metadata() {
        let used = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        kept.push((used, meta.len(), entry.path()));
      }
    }
    kept.sort();
    let mut total: u64 = kept.iter().map(|(_, length, _)| length).sum();
    for (_, freed, path) in kept {
      if total + length <= self.limit {
        break;
      }
      fs::remove_file(path)?;
      total -= freed;
    }
    let path = self.path(content, group);
    let partial = path.with_extension("partial");
    let mut framed = blake3::hash(bytes).as_bytes().to_vec();
    framed.extend_from_slice(bytes);
    fs::write(&partial, framed)?;
    fs::rename(partial, path)
  }

  /// Drops the groups of files that are not in `listed`.
  pub(super) fn retain(&self, listed: &HashSet<String>) {
    let _changing = lock(&self.changing);
    for entry in fs::read_dir(&self.folder).into_iter().flatten().flatten() {
      let name = entry.file_name();
      let name = name.to_string_lossy();
      let content = name.split('-').next().unwrap_or_default();
      if !listed.contains(content) {
        let _ = fs::remove_file(entry.path());
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_cache_stays_in_its_limit_and_drops_what_was_used_longest_ago() -> io::Result<()> {
    let folder = tempfile::tempdir()?;
    let cache = GroupCache::new(folder.path(), 3 * 132);
    let content = ContentId([7; 32]);
    let age = |group: usize, seconds: u64| -> io::Result<()> {
      fs::File::options()
        .write(true)
        .open(cache.path(content, group))?
        .set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(seconds))
    };
    for group in 0..3 {
      cache.put(content, group, &[group as u8; 100])?;
      age(group, group as u64)?;
    }
    assert_eq!(cache.get(content, 0), Some(vec![0; 100]));
    cache.put(content, 3, &[3; 100])?;
    assert_eq!(cache.get(content, 1), None, "group 1 was used longest ago");
    assert!(cache.get(content, 0).is_some() && cache.get(content, 3).is_some());

    let mut damaged = fs::read(cache.path(content, 3))?;
    damaged[40] ^= 1;
    fs::write(cache.path(content, 3), damaged)?;
    assert_eq!(
      cache.get(content, 3),
      None,
      "damaged bytes are not returned"
    );
    Ok(())
  }
}
