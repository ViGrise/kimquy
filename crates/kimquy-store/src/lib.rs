//! Local storage for Kimquy.
//!
//! The store folder keeps layout records, owner lists, shard files, packs of
//! short shards and whole files as plain files, so standard tools back it up
//! and check it. The `redb` index is a cache over the folder, rebuilt by
//! [`Store::reindex`]. Identical shards are stored once, whole files serve
//! their own shards, and a file stays while any owner (a subscribed catalog
//! or a pin) keeps it. See `docs/storage.md`, "Store folder".
//!
//! Still to come in this crate: in-place indexing of publish-folder files.

mod store;

use std::path::PathBuf;

pub use store::{LayoutCache, LinkedFile, Owner, ReindexReport, Store, StoreError, StoreSink};

/// Role of a folder managed by the node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderMode {
  /// The user's own files, published into a catalog they sign.
  Publish,
  /// Shards of subscribed catalogs, managed by the node within a quota.
  Store,
}

/// A folder the node manages.
#[derive(Debug, Clone)]
pub struct Folder {
  /// Absolute path of the folder.
  pub path: PathBuf,
  /// What the folder is used for.
  pub mode: FolderMode,
}
