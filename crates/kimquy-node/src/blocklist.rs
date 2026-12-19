//! The ContentIDs a node refuses to store or serve, whatever catalog lists
//! them: those in `blocklist.local`, and those the blocklist feeds in
//! `blocklist.feeds` list (runtime invariant 4).

use std::collections::HashSet;
use std::sync::RwLock;

use kimquy_catalog::{BlockEntry, CatalogKind};
use kimquy_content::ContentId;

use crate::{Catalogs, NodeConfig, NodeError};

/// The node's blocklist.
#[derive(Debug, Default)]
pub struct Blocklist {
  local: HashSet<ContentId>,
  from_feeds: RwLock<HashSet<ContentId>>,
}

impl Blocklist {
  /// The blocklist of `config`, with the entries of the feeds kept in
  /// `catalogs`.
  pub fn load(config: &NodeConfig, catalogs: &Catalogs) -> Result<Self, NodeError> {
    let blocklist = Self {
      local: config.blocklist_local()?.into_iter().collect(),
      from_feeds: RwLock::default(),
    };
    blocklist.refresh(config, catalogs)?;
    Ok(blocklist)
  }

  /// Reads the feeds of `config` again from `catalogs`. A feed the node has
  /// not synced yet, or a catalog that is no blocklist feed, adds nothing.
  /// Returns how many ContentIDs the feeds block.
  pub fn refresh(&self, config: &NodeConfig, catalogs: &Catalogs) -> Result<usize, NodeError> {
    let mut blocked = HashSet::new();
    for feed in config.blocklist_feeds()? {
      let Some(head) = catalogs.head(&feed)? else {
        continue;
      };
      if head.verify()?.0.header.kind != CatalogKind::Blocklist {
        continue;
      }
      if let Some((_, view)) = catalogs.view::<BlockEntry>(&feed)? {
        blocked.extend(view.iter().map(|(_, visible)| visible.entry.content_id));
      }
    }
    let count = blocked.len();
    *self
      .from_feeds
      .write()
      .unwrap_or_else(|poisoned| poisoned.into_inner()) = blocked;
    Ok(count)
  }

  /// Whether the node refuses `content`.
  pub fn contains(&self, content: &ContentId) -> bool {
    self.local.contains(content)
      || self
        .from_feeds
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .contains(content)
  }
}
