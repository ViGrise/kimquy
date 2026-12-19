//! The store's error type.

use std::io;

use kimquy_content::{ContentError, ContentId};
use kimquy_erasure::{ErasureError, ShardId};

/// Errors from the store.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
  /// Reading or writing a file failed.
  #[error("I/O error: {0}")]
  Io(#[from] io::Error),
  /// The index database failed.
  #[error("index error: {0}")]
  Index(String),
  /// Another process, such as a running node, has the store open.
  #[error("another process has the store open")]
  InUse,
  /// A stored shard or whole file no longer matches its hash.
  #[error("shard {0:?} is corrupt or its whole file changed")]
  Corrupt(ShardId),
  /// A shard does not match the layout the store holds for its file.
  #[error("shard {0:?} does not match the layout of its file")]
  Mismatch(ShardId),
  /// The store already holds a different layout for this file.
  #[error("the store holds another layout for {0}")]
  LayoutConflict(ContentId),
  /// The store holds no layout for this file.
  #[error("no layout for {0}")]
  NoLayout(ContentId),
  /// A whole file path is absolute or leaves the `files` folder.
  #[error("unsafe file path {0}")]
  UnsafePath(String),
  /// A whole file does not hash to its ContentID, or cannot be regenerated
  /// into the stored stream its layout describes.
  #[error("whole file does not match {0}")]
  WholeFileMismatch(ContentId),
  /// Hashing, compressing or decompressing failed.
  #[error(transparent)]
  Content(#[from] ContentError),
  /// Encoding or reading a layout failed.
  #[error(transparent)]
  Erasure(#[from] ErasureError),
}

impl From<redb::DatabaseError> for StoreError {
  fn from(e: redb::DatabaseError) -> Self {
    match e {
      redb::DatabaseError::DatabaseAlreadyOpen => Self::InUse,
      other => Self::Index(other.to_string()),
    }
  }
}

macro_rules! index_error {
  ($($t:ty),*) => {$(
    impl From<$t> for StoreError {
      fn from(e: $t) -> Self {
        StoreError::Index(e.to_string())
      }
    }
  )*};
}
index_error!(
  redb::TransactionError,
  redb::TableError,
  redb::StorageError,
  redb::CommitError
);
