//! What can go wrong in a call, told in words for the person who made it.

/// Why a call failed.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
  /// The node, its store or its configuration.
  #[error(transparent)]
  Node(#[from] kimquy_node::NodeError),
  /// A catalog on this machine.
  #[error(transparent)]
  Catalog(#[from] kimquy_catalog::CatalogError),
  /// The search index.
  #[error(transparent)]
  Search(#[from] kimquy_search::SearchError),
  /// A file or folder.
  #[error(transparent)]
  Io(#[from] std::io::Error),
  /// Something the interface asked for that cannot be done.
  #[error("{0}")]
  Refused(String),
}

pub(crate) fn refused(message: impl Into<String>) -> ApiError {
  ApiError::Refused(message.into())
}
