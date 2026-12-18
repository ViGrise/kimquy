//! The Kimquy node.
//!
//! Wires the layers together: watches publish folders, manages the store,
//! syncs catalogs, serves and fetches shards, and runs replication. See
//! `docs/design.md`, sections 2 and 9.

mod catalogs;
mod config;
mod node;
mod provider;
mod publish;
mod sync;

pub use catalogs::Catalogs;
pub use config::{NodeConfig, OPTIONS, OptionSpec, Origin, Scope, Value, parse_size};
pub use node::{Node, SEARCH_FOLDER, Upkeep};
pub use provider::NodeProvider;
pub use publish::{FileInfo, create_catalog, publish_file, unpublish_file};
pub use sync::{SyncReport, publish_catalog, sync_catalog};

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
  /// No peer could provide what a sync needs.
  #[error("{0}")]
  Unavailable(String),
}
