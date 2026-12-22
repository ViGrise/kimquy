//! Marks files read from the network the way browsers mark downloads, so the
//! operating system warns before it opens a program among them. Linux has no
//! such mark.

use std::path::Path;

/// Marks `file` as downloaded. A file system that keeps no such marks leaves
/// it unmarked, and the file is as readable as before.
#[cfg(target_os = "macos")]
pub(crate) fn mark_downloaded(file: &Path) {
  use rustix::fs::{XattrFlags, setxattr};
  // Downloaded by this program at this time, and not opened by anyone yet.
  let mark = format!("0081;{:x};Kimquy;", crate::publish::now());
  let _ = setxattr(
    file,
    "com.apple.quarantine",
    mark.as_bytes(),
    XattrFlags::empty(),
  );
}

/// Marks `file` as downloaded. A file system that keeps no such marks leaves
/// it unmarked, and the file is as readable as before.
#[cfg(windows)]
pub(crate) fn mark_downloaded(file: &Path) {
  let mut stream = file.as_os_str().to_owned();
  stream.push(":Zone.Identifier");
  // Zone 3 is the Internet.
  let _ = std::fs::write(stream, "[ZoneTransfer]\r\nZoneId=3\r\n");
}

#[cfg(not(any(target_os = "macos", windows)))]
pub(crate) fn mark_downloaded(_: &Path) {}

#[cfg(all(test, target_os = "macos"))]
mod tests {
  use super::*;

  #[test]
  fn a_downloaded_file_carries_the_mark_the_system_checks() -> std::io::Result<()> {
    let folder = tempfile::tempdir()?;
    let file = folder.path().join("program");
    std::fs::write(&file, "#!/bin/sh\n")?;
    mark_downloaded(&file);
    let mut mark = [0; 64];
    let len = rustix::fs::getxattr(&file, "com.apple.quarantine", &mut mark[..])?;
    assert!(mark[..len].starts_with(b"0081;"));
    Ok(())
  }
}
