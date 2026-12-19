//! Search errors.

/// Errors from the search index.
#[derive(Debug, thiserror::Error)]
pub enum SearchError {
  /// Tantivy failed to read or write the index.
  #[error("search index error: {0}")]
  Index(#[from] tantivy::TantivyError),
  /// The index folder could not be opened.
  #[error("cannot open the search index folder: {0}")]
  Folder(#[from] tantivy::directory::error::OpenDirectoryError),
  /// A catalog entry could not be encoded.
  #[error(transparent)]
  Catalog(#[from] kimquy_catalog::CatalogError),
  /// The index has not been built yet.
  #[error("the search index has not been built yet; run the node first")]
  NotBuilt,
  /// The index was opened read-only.
  #[error("the search index is open read-only")]
  ReadOnly,
  /// Creating the index folder failed.
  #[error("I/O error: {0}")]
  Io(#[from] std::io::Error),
}
