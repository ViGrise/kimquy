//! Catalog state kept by a node: the head of each catalog it knows and the
//! tree nodes of the versions it holds.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use kimquy_catalog::tree::{self, FolderNodes};
use kimquy_catalog::{
  Branch, CatalogHead, CatalogId, CatalogKind, Entry, MergedView, Record, VerifiedCatalog,
};
use kimquy_content::{ContentId, replace_file_synced};

use crate::{NodeError, lock};

/// Catalog files under the store folder: `catalogs/heads/<CatalogID>` and
/// `catalogs/nodes/`.
#[derive(Debug, Clone)]
pub struct Catalogs {
  heads: PathBuf,
  nodes: FolderNodes,
  /// Held while a head is read, merged and written back, so concurrent
  /// merges in one process each see the other's result.
  merging: Arc<Mutex<()>>,
}

impl Catalogs {
  /// Opens the catalog folders under `store`, creating them when missing.
  pub fn open(store: &Path) -> Result<Self, NodeError> {
    let heads = store.join("catalogs").join("heads");
    fs::create_dir_all(&heads)?;
    Ok(Self {
      heads,
      nodes: FolderNodes::open(&store.join("catalogs").join("nodes"))?,
      merging: Arc::new(Mutex::new(())),
    })
  }

  /// The tree nodes the node holds. Cloning the store is cheap; every clone
  /// writes to the same folder.
  pub fn nodes(&self) -> FolderNodes {
    self.nodes.clone()
  }

  fn head_path(&self, catalog: &CatalogId) -> PathBuf {
    self.heads.join(catalog.to_string())
  }

  /// The kept head of `catalog`; `None` when the node keeps none. A head that
  /// cannot be read, damaged or in another version of the format, counts as
  /// none: it is a copy, and the next sync replaces it.
  pub fn head(&self, catalog: &CatalogId) -> Result<Option<CatalogHead>, NodeError> {
    match fs::read(self.head_path(catalog)) {
      Ok(bytes) => Ok(CatalogHead::decode(&bytes).ok()),
      Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
      Err(e) => Err(e.into()),
    }
  }

  /// Every catalog whose head the node keeps.
  pub fn known(&self) -> Result<Vec<CatalogId>, NodeError> {
    let mut known = Vec::new();
    for entry in fs::read_dir(&self.heads)? {
      if let Some(Ok(id)) = entry?.file_name().to_str().map(str::parse::<CatalogId>) {
        known.push(id);
      }
    }
    known.sort();
    Ok(known)
  }

  /// The verified header and merged view of `catalog` from the trees the
  /// node holds. `E` is what the catalog lists: [`kimquy_catalog::Record`] for
  /// a content catalog. `None` when the node keeps no head of the catalog, or
  /// when the catalog is of another kind.
  pub fn view<E: Entry>(
    &self,
    catalog: &CatalogId,
  ) -> Result<Option<(VerifiedCatalog, MergedView<E>)>, NodeError> {
    let Some(head) = self.head(catalog)? else {
      return Ok(None);
    };
    let (verified, roots) = head.verify()?;
    if verified.header.kind != E::KIND {
      return Ok(None);
    }
    let nodes = self.nodes();
    let branches = roots
      .iter()
      .map(|root| Ok((root.signer.id(), Branch::<E>::load(&nodes, root)?)))
      .collect::<Result<Vec<_>, NodeError>>()?;
    let view = MergedView::new(branches.iter().map(|(signer, branch)| (*signer, branch)));
    Ok(Some((verified, view)))
  }

  /// The record of the file `content` in `catalog`, looked up without
  /// loading the catalog. `None` when the catalog lists other things, or no
  /// signer added the file.
  pub(crate) fn record(
    &self,
    catalog: &CatalogId,
    content: &ContentId,
  ) -> Result<Option<Record>, NodeError> {
    let Some(head) = self.head(catalog)? else {
      return Ok(None);
    };
    let (verified, roots) = head.verify()?;
    if verified.header.kind != CatalogKind::Content {
      return Ok(None);
    }
    for root in &roots {
      // A branch whose trees are still on their way is passed over.
      if let Ok(Some(bytes)) = tree::get(&self.nodes(), &root.records, &content.0) {
        return Ok(Some(Record::decode(&bytes)?));
      }
    }
    Ok(None)
  }

  /// Merges `head` into the kept head after verifying it. Returns whether
  /// the kept head changed.
  pub fn merge_head(&self, head: &CatalogHead) -> Result<bool, NodeError> {
    head.verify()?;
    let catalog = head.catalog()?;
    let _merging = lock(&self.merging);
    let merged = match self.head(&catalog)? {
      Some(kept) => kept.merge(head)?,
      None => head.merge(head)?,
    };
    let bytes = merged.encode()?;
    let path = self.head_path(&catalog);
    if fs::read(&path).ok().as_deref() == Some(bytes.as_slice()) {
      return Ok(false);
    }
    replace_file_synced(&path, &bytes)?;
    Ok(true)
  }
}
