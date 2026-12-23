//! Catalogs for Kimquy.
//!
//! A catalog is a header signed by its owner key and one branch per signer
//! key, each with Merkle search trees of entries and tombstones; subscribers
//! see the merged view. The header's [`CatalogKind`] says what the entries
//! are: file [`Record`]s, catalogs listed by a directory ([`DirectoryEntry`]),
//! or blocked ContentIDs ([`BlockEntry`]). A catalog is named by a
//! [`CatalogId`] that survives key rotation. Every entry carries a
//! [`License`]; the field is never optional. See `docs/catalogs.md`.
//!
//! Every part is deterministic CBOR ([`kimquy_content::cbor`]) and is covered
//! by the test vectors in `tests/vectors/catalog-v2.json` and `catalog-v3.json`.

mod branch;
mod chain;
mod directory;
mod entry;
mod head;
mod header;
mod keys;
mod license;
mod merge;
mod params;
mod record;
pub mod tree;

pub use branch::{Branch, BranchEdit, BranchRoot};
pub use chain::{HeaderChain, VerifiedCatalog};
pub use directory::{BlockEntry, DirectoryEntry};
pub use entry::Entry;
pub use head::{CatalogHead, MAX_HEAD};
pub use header::{CatalogKind, Genesis, Header, Kept, OwnerRequest, Reset, Revoked, Signer};
pub use keys::{CatalogId, KeyId, PUBLIC_KEY_LEN, PublicKey, SECRET_KEY_LEN, SigningKey};
pub use license::{Jurisdictions, License};
pub use merge::{MergedView, Visible};
pub use params::{BlockChoice, CompressionCodec, PublisherParams};
pub use record::{Record, RemovalReason, SourceRef, Tombstone};

use std::fmt;

use kimquy_content::cbor::CborError;
use kimquy_content::write_hex;

/// Version of the format of every catalog part but the header and the owner
/// request, which have version 3. Bump the version of a part with every change
/// to it.
pub const CATALOG_FORMAT: u64 = 2;

/// Errors from reading, verifying or building catalogs.
#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
  /// A catalog part is malformed or breaks a limit of the format.
  #[error("invalid catalog data: {0}")]
  Invalid(String),
  /// A signature does not verify.
  #[error("bad signature on {0}")]
  Signature(&'static str),
  /// A key cannot be made or used.
  #[error("{0}")]
  Key(&'static str),
  /// The headers and resets do not form a valid owner chain.
  #[error("invalid owner chain: {0}")]
  Chain(String),
  /// A tree node is not available from the node source.
  #[error("tree node {0} is missing")]
  MissingNode(tree::NodeHash),
  /// Reading or writing catalog files failed.
  #[error("I/O error: {0}")]
  Io(String),
  /// An entry conflicts with the branch it is added to.
  #[error("{0}")]
  Conflict(String),
}

impl From<CborError> for CatalogError {
  fn from(e: CborError) -> Self {
    Self::Invalid(e.0)
  }
}

/// Fails with [`CatalogError::Invalid`] unless `cond` holds.
fn ensure(cond: bool, message: impl FnOnce() -> String) -> Result<(), CatalogError> {
  if cond {
    Ok(())
  } else {
    Err(CatalogError::Invalid(message()))
  }
}

/// Checks that `text` is at most `max` bytes; `what` names it in errors.
fn check_len(text: &str, max: usize, what: &str) -> Result<(), CatalogError> {
  ensure(text.len() <= max, || {
    format!("{what} is longer than {max} bytes")
  })
}

/// Checks that a list has at most `max` items; `what` names it in errors.
fn check_count<T>(items: &[T], max: usize, what: &str) -> Result<(), CatalogError> {
  ensure(items.len() <= max, || {
    format!("{what} has more than {max} entries")
  })
}

/// Shows a key as lowercase hexadecimal in messages.
struct Hex<'a>(&'a [u8]);

impl fmt::Display for Hex<'_> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write_hex(f, self.0)
  }
}
