//! What the store keeps of each file the content catalogs list, page by
//! page, so a listing of any size fits the control channel.

use kimquy_catalog::{CatalogId, CatalogKind, Record};
use kimquy_content::ContentId;
use kimquy_store::Store;

use crate::{Catalogs, NodeError};

/// Files per page of a listing.
pub const LIST_PAGE: usize = 1000;

/// One file a content catalog lists, and what the store keeps of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredFile {
  /// The catalog.
  pub catalog: CatalogId,
  /// The file.
  pub content: ContentId,
  /// Its path in the catalog.
  pub path: String,
  /// Its license id.
  pub license: String,
  /// Its size in bytes.
  pub size: u64,
  /// Whether the store keeps it whole, in `files/` or where it is linked.
  pub whole: bool,
  /// Shards of it the store keeps; a whole file serves them all.
  pub shards: u64,
}

/// A page of a listing; `more` says whether a later page follows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
  /// The files, ordered by catalog, then ContentID.
  pub files: Vec<StoredFile>,
  /// Whether files follow the last one.
  pub more: bool,
}

/// The files of `only`, or of every content catalog the node knows, after
/// `after` in the listing's order, at most [`LIST_PAGE`] of them.
pub(crate) fn list(
  catalogs: &Catalogs,
  store: &Store,
  only: Option<CatalogId>,
  after: Option<(CatalogId, ContentId)>,
) -> Result<Listing, NodeError> {
  let store_error = |e: kimquy_store::StoreError| NodeError::Unavailable(e.to_string());
  let mut known = match only {
    Some(catalog) => vec![catalog],
    None => catalogs.known()?,
  };
  known.sort();
  let mut files = Vec::new();
  for catalog in known {
    if after.is_some_and(|(at, _)| catalog < at) {
      continue;
    }
    let Some((verified, view)) = catalogs.view::<Record>(&catalog)? else {
      continue;
    };
    if verified.header.kind != CatalogKind::Content {
      continue;
    }
    let mut records: Vec<&Record> = view.iter().map(|(_, v)| &v.entry).collect();
    records.sort_by_key(|r| r.content_id.0);
    for record in records {
      if after.is_some_and(|at| (catalog, record.content_id) <= at) {
        continue;
      }
      if files.len() == LIST_PAGE {
        return Ok(Listing { files, more: true });
      }
      let content = record.content_id;
      files.push(StoredFile {
        catalog,
        content,
        path: record.path.clone(),
        license: record.license.id().to_string(),
        size: record.size,
        whole: store
          .whole_file_path(content)
          .map_err(store_error)?
          .is_some(),
        shards: store.shards_of(content).map_err(store_error)?.len() as u64,
      });
    }
  }
  Ok(Listing { files, more: false })
}
