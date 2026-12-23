//! The ContentIDs a node refuses to store or serve, whatever catalog lists
//! them: those in `blocklist.local`, and those the blocklist feeds in
//! `blocklist.feeds` list (runtime invariant 4).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

use kimquy_catalog::{BlockEntry, CatalogId, Entry, Tombstone, tree};
use kimquy_content::ContentId;

use crate::{Catalogs, NodeConfig, NodeError};

/// The node's blocklist.
#[derive(Debug, Default)]
pub struct Blocklist {
  local: RwLock<HashSet<ContentId>>,
  /// What each feed blocks.
  from_feeds: RwLock<HashMap<CatalogId, HashSet<ContentId>>>,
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
  /// that is no blocklist feed, adds nothing, and one that cannot be read
  /// blocks what it did before. Returns how many ContentIDs the feeds block.
  pub fn refresh(&self, config: &NodeConfig, catalogs: &Catalogs) -> Result<usize, NodeError> {
    let local: HashSet<ContentId> = config.blocklist_local()?.into_iter().collect();
    let changed = *read(&self.local) != local;
    *write(&self.local) = local;
    let mut blocked = HashMap::new();
    for feed in config.blocklist_feeds()? {
      let listed = match catalogs.view::<BlockEntry>(&feed) {
        Ok(Some((_, view))) => view
          .iter()
          .map(|(_, visible)| visible.entry.content_id)
          .collect(),
        Ok(None) => continue,
        Err(_) => match blocked_keys(catalogs, &feed) {
          Ok(keys) => keys,
          Err(_) => read(&self.from_feeds)
            .get(&feed)
            .cloned()
            .unwrap_or_default(),
        },
      };
      blocked.insert(feed, listed);
    }
    let count = blocked.values().flatten().collect::<HashSet<_>>().len();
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
    read(&self.local).contains(content)
      || read(&self.from_feeds)
        .values()
        .any(|feed| feed.contains(content))
  }
}

/// The ContentIDs `feed` blocks, told by the keys of its entries, when one of
/// them cannot be read, as an entry of a later version. Such an entry blocks
/// its file whatever tombstones say, which carry a time to compare with one
/// that is not known.
fn blocked_keys(catalogs: &Catalogs, feed: &CatalogId) -> Result<HashSet<ContentId>, NodeError> {
  let Some(head) = catalogs.head(feed)? else {
    return Ok(HashSet::new());
  };
  let (_, roots) = head.verify()?;
  let nodes = catalogs.nodes();
  let mut blocked: HashMap<[u8; 32], u64> = HashMap::new();
  for root in &roots {
    tree::for_each(&nodes, &root.records, |key, bytes| {
      let time = BlockEntry::decode(bytes).map_or(u64::MAX, |entry| entry.time);
      let latest = blocked.entry(*key).or_default();
      *latest = time.max(*latest);
      Ok(())
    })?;
  }
  for root in &roots {
    tree::for_each(&nodes, &root.tombstones, |key, bytes| {
      let lifted = Tombstone::decode(bytes).map_or(0, |tombstone| tombstone.time);
      if blocked.get(key).is_some_and(|time| *time <= lifted) {
        blocked.remove(key);
      }
      Ok(())
    })?;
  }
  Ok(blocked.into_keys().map(ContentId).collect())
}

fn read<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
  lock.read().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn write<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
  lock
    .write()
    .unwrap_or_else(|poisoned| poisoned.into_inner())
}
