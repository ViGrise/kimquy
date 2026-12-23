//! The ContentIDs a node refuses to store or serve, whatever catalog lists
//! them: those in `blocklist.local`, and those the blocklist feeds in
//! `blocklist.feeds` list (runtime invariant 4).

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

use kimquy_catalog::BlockEntry;
use kimquy_content::ContentId;

use crate::{Catalogs, NodeConfig, NodeError};

/// The node's blocklist.
#[derive(Debug, Default)]
pub struct Blocklist {
  local: RwLock<HashSet<ContentId>>,
  from_feeds: RwLock<HashSet<ContentId>>,
  /// Counts the refreshes that changed something.
  revision: AtomicU64,
}

impl Blocklist {
  /// The blocklist of `config`, with the entries of the feeds kept in
  /// `catalogs`.
  pub fn load(config: &NodeConfig, catalogs: &Catalogs) -> Result<Self, NodeError> {
    let blocklist = Self::default();
    blocklist.refresh(config, catalogs)?;
    Ok(blocklist)
  }

  /// Takes `blocklist.local` of `config` and reads the feeds of `config`
  /// again from `catalogs`. A feed the node has not synced yet, or a catalog
  /// that is no blocklist feed, adds nothing. Returns how many ContentIDs
  /// the feeds block.
  pub fn refresh(&self, config: &NodeConfig, catalogs: &Catalogs) -> Result<usize, NodeError> {
    let local: HashSet<ContentId> = config.blocklist_local()?.into_iter().collect();
    let changed = *read(&self.local) != local;
    *write(&self.local) = local;
    let mut blocked = HashSet::new();
    for feed in config.blocklist_feeds()? {
      if let Some((_, view)) = catalogs.view::<BlockEntry>(&feed)? {
        blocked.extend(view.iter().map(|(_, visible)| visible.entry.content_id));
      }
    }
    let count = blocked.len();
    let changed = changed || *read(&self.from_feeds) != blocked;
    *write(&self.from_feeds) = blocked;
    if changed {
      self.revision.fetch_add(1, Ordering::Relaxed);
    }
    Ok(count)
  }

  /// A number that differs once the blocklist changed.
  pub(crate) fn revision(&self) -> u64 {
    self.revision.load(Ordering::Relaxed)
  }

  /// Whether the node refuses `content`.
  pub fn contains(&self, content: &ContentId) -> bool {
    read(&self.local).contains(content) || read(&self.from_feeds).contains(content)
  }
}

fn read<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
  lock.read().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn write<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
  lock
    .write()
    .unwrap_or_else(|poisoned| poisoned.into_inner())
}
