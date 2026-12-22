//! Removal of the temporary files that a node stopped in the middle of its
//! work left in the store folder.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use kimquy_content::TEMPORARY_EXTENSION;

/// Folder in the store folder that holds temporary files alone.
const SCRATCH_FOLDER: &str = "tmp";
/// Extension of the compressed copies the store reads frame tables from.
const FRAMES_EXTENSION: &str = "kimquy-frames";
/// Modification times are this coarse on some file systems.
const CLOCK_STEP: Duration = Duration::from_secs(2);

/// Removes in the background what earlier runs left in `store_folder`. The
/// caller has the store open, which one process at a time can, so a temporary
/// file older than this call belongs to nobody. A large store takes a while
/// to walk, and the thread holds up neither the start of the node nor its
/// end.
pub(super) fn clean(store_folder: &Path) {
  let folder = store_folder.to_path_buf();
  let started = SystemTime::now();
  std::thread::spawn(move || remove(&folder, started - CLOCK_STEP));
}

/// Removes the temporary files under `store_folder` last written before
/// `before`. Files it cannot read or remove wait for the next start.
fn remove(store_folder: &Path, before: SystemTime) {
  let scratch = store_folder.join(SCRATCH_FOLDER);
  let mut pending: Vec<PathBuf> = vec![store_folder.to_path_buf()];
  while let Some(folder) = pending.pop() {
    for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
      let path = entry.path();
      let Ok(kind) = entry.file_type() else {
        continue;
      };
      if kind.is_dir() {
        pending.push(path);
        continue;
      }
      let temporary = path.starts_with(&scratch)
        || path
          .extension()
          .is_some_and(|e| e == TEMPORARY_EXTENSION || e == FRAMES_EXTENSION);
      let old = || {
        entry
          .metadata()
          .and_then(|meta| meta.modified())
          .is_ok_and(|written| written < before)
      };
      if kind.is_file() && temporary && old() {
        let _ = fs::remove_file(path);
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_temporary_files_of_earlier_runs_are_removed() -> std::io::Result<()> {
    let store = tempfile::tempdir()?;
    let started = SystemTime::now();
    let write = |name: &str, age: u64| -> std::io::Result<PathBuf> {
      let path = store.path().join(name);
      fs::create_dir_all(path.parent().unwrap_or(store.path()))?;
      fs::write(&path, "bytes")?;
      let file = fs::File::options().write(true).open(&path)?;
      file.set_modified(started - Duration::from_secs(age))?;
      Ok(path)
    };
    let removed = [
      write("shards/ab/71-3.kimquy-tmp", 60)?,
      write("files/book/71-4.kimquy-frames", 60)?,
      write("tmp/publish-1700000000", 60)?,
    ];
    let kept = [
      write("shards/ab/abcd", 60)?,
      write("files/book/text.tmp", 60)?,
      write("shards/ab/72-1.kimquy-tmp", 0)?,
      write("tmp/publish-1800000000", 0)?,
    ];
    remove(store.path(), started - CLOCK_STEP);
    for path in &removed {
      assert!(!path.exists(), "{} stays", path.display());
    }
    for path in &kept {
      assert!(path.exists(), "{} is gone", path.display());
    }
    Ok(())
  }
}
