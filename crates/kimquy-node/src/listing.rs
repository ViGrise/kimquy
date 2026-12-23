//! What the store keeps of each file the content catalogs list, page by
//! page, so a listing of any size fits the control channel.

use std::collections::HashMap;
use std::ops::Range;

use kimquy_catalog::{CatalogId, Record};
use kimquy_content::ContentId;
use kimquy_store::Store;

use crate::{Catalogs, NodeError};

/// Files per page of a listing.
pub const LIST_PAGE: usize = 1000;

/// Folders and files per page of a [`CatalogFolder`].
pub const FOLDER_PAGE: usize = 200;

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

/// A folder inside another, with all that is below it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subfolder {
  /// Its name.
  pub name: String,
  /// How many files it holds, at any depth.
  pub files: u64,
  /// Their size in bytes.
  pub bytes: u64,
}

/// A page of what one folder of a catalog holds: its folders by name, then
/// its files by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogFolder {
  /// The folders directly in it.
  pub folders: Vec<Subfolder>,
  /// The files directly in it.
  pub files: Vec<StoredFile>,
  /// Whether more follows.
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
    let Some((_, view)) = catalogs.view::<Record>(&catalog)? else {
      continue;
    };
    let mut records: Vec<&Record> = view.iter().map(|(_, v)| &v.entry).collect();
    records.sort_by_key(|r| r.content_id.0);
    for record in records {
      if after.is_some_and(|at| (catalog, record.content_id) <= at) {
        continue;
      }
      if files.len() == LIST_PAGE {
        return Ok(Listing { files, more: true });
      }
      files.push(stored(store, catalog, record)?);
    }
  }
  Ok(Listing { files, more: false })
}

/// What the folder `path` of `catalog` holds after its first `skip` folders
/// and files, at most [`FOLDER_PAGE`] of them. The empty path is the
/// catalog's top folder.
pub(crate) fn folder(
  catalogs: &Catalogs,
  store: &Store,
  catalog: CatalogId,
  path: &str,
  skip: u64,
) -> Result<CatalogFolder, NodeError> {
  let view = catalogs.view::<Record>(&catalog)?;
  let inside = if path.is_empty() {
    String::new()
  } else {
    format!("{path}/")
  };
  let mut folders: HashMap<&str, (u64, u64)> = HashMap::new();
  let mut files: Vec<(&str, &Record)> = Vec::new();
  for (_, listed) in view.iter().flat_map(|(_, view)| view.iter()) {
    let record = &listed.entry;
    let Some(rest) = record.path.strip_prefix(&inside) else {
      continue;
    };
    match rest.split_once('/') {
      Some((name, _)) => {
        let (files, bytes) = folders.entry(name).or_default();
        *files += 1;
        *bytes = bytes.saturating_add(record.size);
      }
      None => files.push((rest, record)),
    }
  }
  let mut folders: Vec<Subfolder> = folders
    .into_iter()
    .map(|(name, (files, bytes))| Subfolder {
      name: name.to_string(),
      files,
      bytes,
    })
    .collect();
  folders.sort_by_cached_key(|folder| (folder.name.to_lowercase(), folder.name.clone()));
  // Publishers may each list a file at the same path.
  files.sort_by_cached_key(|(name, record)| (name.to_lowercase(), *name, record.content_id.0));

  let (shown_folders, shown_files, more) = page(folders.len(), files.len(), skip);
  let folders = folders.drain(shown_folders).collect();
  let files = files
    .drain(shown_files)
    .map(|(_, record)| stored(store, catalog, record))
    .collect::<Result<_, _>>()?;
  Ok(CatalogFolder {
    folders,
    files,
    more,
  })
}

/// The page of a folder after its first `skip` entries, as ranges of its
/// folders and of its files, which follow them, and whether more follows.
pub(crate) fn page(folders: usize, files: usize, skip: u64) -> (Range<usize>, Range<usize>, bool) {
  let all = folders + files;
  let from = usize::try_from(skip).unwrap_or(usize::MAX).min(all);
  let to = all.min(from.saturating_add(FOLDER_PAGE));
  let in_files = |at: usize| at.saturating_sub(folders);
  (
    from.min(folders)..to.min(folders),
    in_files(from)..in_files(to),
    to < all,
  )
}

/// What `store` keeps of the file of `record`.
fn stored(store: &Store, catalog: CatalogId, record: &Record) -> Result<StoredFile, NodeError> {
  let store_error = |e: kimquy_store::StoreError| NodeError::Unavailable(e.to_string());
  let content = record.content_id;
  Ok(StoredFile {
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
  })
}
