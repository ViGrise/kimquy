//! What a node puts in the directories and blocklists it publishes.

use kimquy_catalog::{
  BlockEntry, CatalogId, DirectoryEntry, Entry, License, RemovalReason, Tombstone,
};
use kimquy_content::ContentId;

use crate::publish::{change_time, update_branch};
use crate::{NodeError, Publisher};

/// License of the text of the entries this node writes: facts about a
/// catalog or a block, free for every directory and blocklist to copy.
const ENTRY_LICENSE: &str = "CC0-1.0";

/// What a directory says about a catalog it lists.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListingInfo {
  /// Its name; that of its header when `None` and this node knows the catalog.
  pub name: Option<String>,
  /// What it holds; that of its header when `None`.
  pub description: Option<String>,
}

impl Publisher {
  /// Lists `catalog` in `directory`, a directory this node publishes, or
  /// changes what it says about it. What `info` leaves out comes from the
  /// catalog's own header.
  pub fn list_catalog(
    &self,
    directory: CatalogId,
    catalog: CatalogId,
    info: ListingInfo,
  ) -> Result<(), NodeError> {
    let header = match self.catalogs().head(&catalog)? {
      Some(head) => Some(head.verify()?.0.header),
      None => None,
    };
    let name = info
      .name
      .or_else(|| header.as_ref().map(|h| h.name.clone()))
      .ok_or_else(|| {
        NodeError::Refused(format!(
          "this node does not know catalog {catalog}, so its listing needs a name"
        ))
      })?;
    let _changing = self.changing();
    update_branch::<DirectoryEntry>(self.folder(), self.catalogs(), directory, |branch| {
      let time = change_time(branch, &catalog.0)?;
      branch.add(DirectoryEntry {
        catalog,
        name,
        description: info
          .description
          .or_else(|| header.as_ref().and_then(|h| h.description.clone())),
        languages: header
          .as_ref()
          .map(|h| h.languages.clone())
          .unwrap_or_default(),
        homepage: header.as_ref().and_then(|h| h.homepage.clone()),
        license: License::Spdx(ENTRY_LICENSE.into()),
        attribution: None,
        added: branch.entry(&catalog.0)?.map_or(time, |e| e.added),
        time,
        extensions: vec![],
      })?;
      Ok(true)
    })
  }

  /// Takes `catalog` off `directory`.
  pub fn unlist_catalog(&self, directory: CatalogId, catalog: CatalogId) -> Result<(), NodeError> {
    self.remove_entry::<DirectoryEntry>(directory, catalog.0)
  }

  /// Blocks `content` in `blocklist`, a blocklist this node publishes, for
  /// every node that follows it.
  pub fn block(
    &self,
    blocklist: CatalogId,
    content: ContentId,
    reason: RemovalReason,
    note: Option<String>,
  ) -> Result<(), NodeError> {
    let _changing = self.changing();
    update_branch::<BlockEntry>(self.folder(), self.catalogs(), blocklist, |branch| {
      let time = change_time(branch, &content.0)?;
      branch.add(BlockEntry {
        content_id: content,
        reason,
        note,
        license: License::Spdx(ENTRY_LICENSE.into()),
        time,
        extensions: vec![],
      })?;
      Ok(true)
    })
  }

  /// Lifts the block of `content` in `blocklist`.
  pub fn unblock(&self, blocklist: CatalogId, content: ContentId) -> Result<(), NodeError> {
    self.remove_entry::<BlockEntry>(blocklist, content.0)
  }

  fn remove_entry<E: Entry>(&self, catalog: CatalogId, key: [u8; 32]) -> Result<(), NodeError> {
    let _changing = self.changing();
    let listed = self
      .catalogs()
      .view::<E>(&catalog)?
      .is_some_and(|(_, view)| view.get(&key).is_some());
    if !listed {
      return Err(NodeError::Refused(format!(
        "{} is not in catalog {catalog}",
        ContentId(key)
      )));
    }
    update_branch::<E>(self.folder(), self.catalogs(), catalog, |branch| {
      let time = change_time(branch, &key)?;
      branch.remove(Tombstone {
        key,
        reason: RemovalReason::Other,
        note: None,
        time,
        extensions: vec![],
      })?;
      Ok(true)
    })
  }
}
