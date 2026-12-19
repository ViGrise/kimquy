//! Watching publish folders, so a change is published within seconds
//! instead of at the next upkeep round. The rounds scan every folder all
//! the same, so a system that reports no changes, as for a network drive,
//! only makes publishing slower.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::{Notify, mpsc};
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout};

use super::PublishFolder;

/// How long a folder stays quiet before it is scanned, so a file being
/// copied is read once.
const QUIET: Duration = Duration::from_secs(2);

/// Longest wait for a folder that is never quiet.
const LONGEST: Duration = Duration::from_secs(60);

/// The watched folders of a running node. Dropping it ends the watch.
pub(crate) struct FolderWatch {
  _watcher: RecommendedWatcher,
  task: JoinHandle<()>,
}

impl Drop for FolderWatch {
  fn drop(&mut self) {
    self.task.abort();
  }
}

impl FolderWatch {
  /// Watches `folders` and wakes `changed` after each burst of changes.
  /// `None` when there is nothing to watch or the system cannot.
  pub(crate) fn start(
    folders: &[PublishFolder],
    store_folder: &Path,
    changed: Arc<Notify>,
  ) -> Option<Self> {
    if folders.is_empty() {
      return None;
    }
    let store = canonical(store_folder);
    let (seen, mut events) = mpsc::unbounded_channel();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
      // Reading a file, which the node does itself, is no change.
      let changes = event.is_ok_and(|event| {
        !matches!(event.kind, EventKind::Access(_))
          && !event.paths.iter().all(|path| path.starts_with(&store))
      });
      if changes {
        let _ = seen.send(());
      }
    })
    .ok()?;
    let mut watched = 0;
    for folder in folders {
      if watcher
        .watch(&canonical(&folder.path), RecursiveMode::Recursive)
        .is_ok()
      {
        watched += 1;
      }
    }
    if watched == 0 {
      return None;
    }
    let task = tokio::spawn(async move {
      while events.recv().await.is_some() {
        let latest = Instant::now() + LONGEST;
        while Instant::now() < latest && matches!(timeout(QUIET, events.recv()).await, Ok(Some(())))
        {
        }
        changed.notify_one();
      }
    });
    Some(Self {
      _watcher: watcher,
      task,
    })
  }
}

/// Systems report changes under canonical paths.
fn canonical(path: &Path) -> PathBuf {
  std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}
