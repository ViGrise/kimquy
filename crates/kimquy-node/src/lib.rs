//! The Kimquy node.
//!
//! Wires the layers together: watches publish folders, manages the store,
//! syncs catalogs, serves and fetches shards, and runs replication. See
//! `docs/architecture.md`.

mod arrivals;
mod blocklist;
mod catalogs;
mod commands;
mod config;
mod control;
mod downloaded;
mod editing;
mod entries;
mod folder;
mod guests;
mod handed;
mod import;
mod keys;
mod license;
mod listing;
pub mod locate;
mod mount;
mod node;
mod ownership;
mod parallel;
mod provider;
mod publish;
mod sync;
mod updates;

pub use arrivals::Arrived;
pub use blocklist::Blocklist;
pub use catalogs::Catalogs;
pub use commands::Commands;
pub use config::{
  Applies, BLOCK_SIZES, ConfigEdit, GuestDownloads, NodeConfig, OPTIONS, OptionInfo, OptionSpec,
  Origin, Scope, Value, option_info, parse_block_size, parse_size,
};
pub use control::{CONTROL_FILE, ControlClient};
pub use editing::{CatalogDetails, CatalogEdit, SignerDetails};
pub use entries::ListingInfo;
pub use folder::{
  Declared, FileRoots, FileSettings, FilesPage, FolderFile, FolderInside, FolderReport, FoundFile,
  FoundFolder, IGNORE_FILE, InnerFolder, Measured, Names, PublishFolder, PublishFolders, Retire,
  SIDECAR_SUFFIX, SettledBy,
};
pub use guests::{
  AboutNode, ByTime, GuestCatalog, GuestChanges, GuestDownload, GuestError, GuestFile, GuestFolder,
  GuestHealth, GuestMap, GuestNode, GuestRecord, Guests,
};
pub use handed::{Given, NewRecovery};
pub use import::{Imported, Importer};
pub use keys::{CatalogKeys, KeyRole, RecoveryKey};
pub use kimquy_net::Route;
pub use license::{license_from, parse_license, parse_source};
pub use listing::{CatalogFolder, FOLDER_PAGE, LIST_PAGE, Listing, StoredFile, Subfolder};
pub use node::{
  ALERT_EVERY, Activity, Alert, Audits, CatalogOverview, CatalogStatus, ESTABLISHED_AFTER, Event,
  FileStatus, FileTransfer, Files, Flow, HolderStanding, HolderStatus, MAX_LISTED, MapNode,
  MapRelay, NODE_KEY_FILE, Need, NetworkMap, Node, NodeNames, Overview, PeerId, ReadReport,
  Replication, SEARCH_FOLDER, SeedNode, SeedStatus, Spread, TransferDetails, TransferPeer, Upkeep,
};
pub use provider::NodeProvider;
pub use publish::{FileInfo, NewFile, Placing, Publisher, Reply, Request};
pub use sync::{SyncReport, publish_catalog, sync_catalog};
pub use updates::{WAITING_LISTED, Waiting, WaitingFile};

fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
  // A panic while holding the lock leaves plain data, which stays usable.
  mutex
    .lock()
    .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Version of this node implementation.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Errors from the node.
#[derive(Debug, thiserror::Error)]
pub enum NodeError {
  /// A catalog part failed to read or verify.
  #[error(transparent)]
  Catalog(#[from] kimquy_catalog::CatalogError),
  /// The network failed.
  #[error(transparent)]
  Net(#[from] kimquy_net::NetError),
  /// Reading or writing node files failed.
  #[error("I/O error: {0}")]
  Io(#[from] std::io::Error),
  /// The configuration is invalid.
  #[error("invalid configuration: {0}")]
  Config(String),
  /// A control request or reply is malformed or not allowed.
  #[error("control channel: {0}")]
  Control(String),
  /// The running node refused a control request.
  #[error("{0}")]
  Refused(String),
  /// Another process has the store open, such as a node that is starting
  /// and does not answer commands yet.
  #[error("another process has the store open; a node that starts or stops takes a few seconds")]
  StoreInUse,
  /// No peer could provide what a sync needs.
  #[error("{0}")]
  Unavailable(String),
}
