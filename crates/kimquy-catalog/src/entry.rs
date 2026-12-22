//! What a catalog's records tree holds, chosen by the header's kind.

use crate::tree::Key;
use crate::{CatalogError, CatalogKind};

/// An entry of a records tree: a file record in a content catalog, a
/// catalog listing in a directory, or a blocked ContentID in a blocklist.
/// Every kind shares keys, signing, sync, tombstones and the merged view.
pub trait Entry: Clone + PartialEq + Sized {
  /// The kind of catalog that holds these entries.
  const KIND: CatalogKind;
  /// What the key names, for error messages.
  const KEY_NAME: &'static str;

  /// The tree key: a ContentID, or a CatalogID in a directory.
  fn key(&self) -> Key;

  /// When this version of the entry was published, in seconds since the Unix epoch.
  fn time(&self) -> u64;

  /// Encodes the entry after checking it against the format's limits.
  fn encode(&self) -> Result<Vec<u8>, CatalogError>;

  /// Decodes and checks an entry.
  fn decode(bytes: &[u8]) -> Result<Self, CatalogError>;
}
