//! External sources for Kimquy.
//!
//! Every source other than Kimquy holders is an adapter behind one contract,
//! [`Source`]: it reports the length of an original file and returns byte
//! ranges of it. Built-in adapters and operator plugins ([`PluginSource`])
//! implement it alike. Adapters are untrusted; [`group_shards`] checks their bytes
//! against the layout record and the ContentID. See `docs/design.md`,
//! section 6, "External sources".

pub mod blobs;
pub mod http;
pub mod origin;
pub mod plugin;
mod verify;

use std::io::{self, Write};
use std::ops::Range;

pub use blobs::IrohBlobsSource;
pub use http::HttpSource;
pub use origin::{Origin, Stated, Statement};
pub use plugin::PluginSource;
pub use verify::group_shards;

/// Errors from a source or from checking what it returned.
#[derive(Debug, thiserror::Error)]
pub enum SourceError {
  /// The source could not deliver the bytes.
  #[error("source unavailable: {0}")]
  Unavailable(String),
  /// The identifier is not one this source reads.
  #[error("not an identifier of this source: {0}")]
  Identifier(String),
  /// The source returned bytes that do not match the layout record or the ContentID.
  #[error("the source returned bytes that do not match the layout record")]
  Mismatch,
  /// Reading or writing a local file failed.
  #[error("I/O error: {0}")]
  Io(#[from] io::Error),
}

/// An adapter for one kind of external source.
pub trait Source: Send + Sync {
  /// Its name in the configuration, such as `http` in `sources.http.enabled`.
  fn name(&self) -> &str;
  /// The schemes of the identifiers it reads, as catalog records name them.
  fn schemes(&self) -> Vec<&str>;
  /// Whether fetching shows the node's address to a third party.
  fn exposes_address(&self) -> bool;
  /// Whether [`Source::read`] serves any range, or only a whole file from its start.
  fn supports_ranges(&self) -> bool;
  /// The length of the original file named by `identifier`.
  fn length(&self, identifier: &str) -> Result<u64, SourceError>;
  /// Writes bytes `range` of the original file named by `identifier` to `out`.
  fn read(
    &self,
    identifier: &str,
    range: Range<u64>,
    out: &mut dyn Write,
  ) -> Result<(), SourceError>;
}
