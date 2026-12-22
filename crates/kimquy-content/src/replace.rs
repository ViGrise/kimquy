//! Files replaced as a whole, from any number of threads.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Extension of the files that [`temporary_in`] names.
pub const TEMPORARY_EXTENSION: &str = "kimquy-tmp";

/// A path in `folder` that no other call in this process returns, for a file
/// that is renamed or removed once it is complete. The process ID keeps
/// programs that share a folder apart.
pub fn temporary_in(folder: &Path) -> PathBuf {
  static NEXT: AtomicU64 = AtomicU64::new(0);
  let number = NEXT.fetch_add(1, Ordering::Relaxed);
  folder.join(format!(
    "{}-{number}.{TEMPORARY_EXTENSION}",
    std::process::id()
  ))
}

/// Replaces the file at `path` with `bytes`, creating its folder when
/// missing. Readers see the earlier file or the whole one, and of several
/// writers the last to finish wins. The permissions of the earlier file stay.
pub fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
  replace(path, bytes, false)
}

/// [`replace_file`] for a file that must survive a power loss: its bytes
/// reach the disk before it takes the name.
pub fn replace_file_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
  replace(path, bytes, true)
}

fn replace(path: &Path, bytes: &[u8], sync: bool) -> io::Result<()> {
  let folder = path.parent().unwrap_or(Path::new(""));
  fs::create_dir_all(folder)?;
  let temporary = temporary_in(folder);
  let written = write(&temporary, path, bytes, sync).and_then(|()| fs::rename(&temporary, path));
  if written.is_err() {
    let _ = fs::remove_file(&temporary);
  }
  written
}

fn write(temporary: &Path, path: &Path, bytes: &[u8], sync: bool) -> io::Result<()> {
  let mut file = File::create(temporary)?;
  if let Ok(earlier) = fs::metadata(path) {
    file.set_permissions(earlier.permissions())?;
  }
  file.write_all(bytes)?;
  if sync {
    file.sync_all()?;
  }
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn writers_of_one_file_at_once_all_succeed_and_leave_one_whole_file() -> io::Result<()> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("made/when missing/file");
    let failed = std::thread::scope(|scope| {
      let writers: Vec<_> = (0..4u8)
        .map(|n| {
          let path = &path;
          scope.spawn(move || (0..100).any(|_| replace_file(path, &[n; 5000]).is_err()))
        })
        .collect();
      writers.into_iter().any(|w| w.join().unwrap_or(true))
    });
    assert!(!failed);
    let bytes = fs::read(&path)?;
    assert!(bytes.len() == 5000 && bytes.iter().all(|b| *b == bytes[0]));
    let files = fs::read_dir(folder.path().join("made/when missing"))?.count();
    assert_eq!(files, 1, "no temporary file stays");
    Ok(())
  }

  #[cfg(unix)]
  #[test]
  fn a_replaced_file_keeps_its_permissions() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("secret");
    fs::write(&path, "old")?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    replace_file(&path, b"new")?;
    assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
    Ok(())
  }
}
