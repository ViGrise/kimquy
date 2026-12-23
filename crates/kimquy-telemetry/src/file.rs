//! Log files, one for each day.

use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::fmt::MakeWriter;

/// The log file of the day, `kimquy.<date>.log`, once a folder is open. Clones
/// write to the same one.
#[derive(Clone, Default)]
pub(crate) struct DailyFile(Arc<Mutex<Option<RollingFileAppender>>>);

impl DailyFile {
  fn lock(&self) -> MutexGuard<'_, Option<RollingFileAppender>> {
    self.0.lock().unwrap_or_else(|p| p.into_inner())
  }

  /// Writes in `folder` from now on and keeps the newest `keep` files; 0
  /// writes nowhere.
  pub(crate) fn open(&self, folder: &Path, keep: usize) -> Result<(), String> {
    let mut file = self.lock();
    *file = None;
    if keep == 0 {
      return Ok(());
    }
    create_private(folder).map_err(|e| e.to_string())?;
    let opened = RollingFileAppender::builder()
      .rotation(Rotation::DAILY)
      .filename_prefix("kimquy")
      .filename_suffix("log")
      .max_log_files(keep)
      .build(folder)
      .map_err(|e| e.to_string())?;
    *file = Some(opened);
    Ok(())
  }
}

/// Creates `folder` for this account alone: logs name catalogs, files and
/// peers. A folder that is there keeps its permissions.
fn create_private(folder: &Path) -> io::Result<()> {
  let mut builder = fs::DirBuilder::new();
  builder.recursive(true);
  #[cfg(unix)]
  std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
  builder.create(folder)
}

impl Write for DailyFile {
  fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
    match self.lock().as_mut() {
      Some(file) => file.write(bytes),
      None => Ok(bytes.len()),
    }
  }

  fn flush(&mut self) -> io::Result<()> {
    self.lock().as_mut().map_or(Ok(()), Write::flush)
  }
}

impl<'a> MakeWriter<'a> for DailyFile {
  type Writer = Self;

  fn make_writer(&'a self) -> Self {
    self.clone()
  }
}
