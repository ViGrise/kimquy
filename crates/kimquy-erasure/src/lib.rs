//! Erasure coding for Kimquy.
//!
//! Each group of the stored stream is encoded into data shards plus parity
//! shards with Reed-Solomon; any set of shards as large as the data shard count
//! reconstructs the group. Shard size follows the group length, so a short
//! group is not padded. The layout record carries the codec, the
//! [`CodingParams`] and the hash of every shard, so every shard, parity
//! included, is verified before use. See `docs/storage.md`.

mod file;
mod group;
mod held;
mod layout;
mod params;

pub use file::{
  EncodeOptions, EncodedFile, ShardId, ShardSink, ShardSource, auto_block_size, decode_file,
  encode_file,
};
pub use group::{GroupDecoder, GroupEncoder, encode_group, reconstruct_group, shard_size};
pub use held::{HeldRun, HeldShards};
pub use layout::{LAYOUT_FORMAT, LayoutId, LayoutRecord, LayoutShape};
pub use params::{CodingParams, CodingParamsError};

use kimquy_content::cbor::CborError;
use kimquy_content::{ContentError, ContentId};

/// Errors from encoding, decoding or reading layout records.
#[derive(Debug, thiserror::Error)]
pub enum ErasureError {
  /// Reading or writing failed.
  #[error("I/O error: {0}")]
  Io(#[from] std::io::Error),
  /// Hashing, compressing or decompressing the stored stream failed.
  #[error(transparent)]
  Content(#[from] ContentError),
  /// The coding parameters are invalid.
  #[error("invalid coding parameters: {0}")]
  Params(#[from] CodingParamsError),
  /// The Reed-Solomon codec rejected its input.
  #[error("Reed-Solomon error: {0}")]
  Codec(#[from] reed_solomon_simd::Error),
  /// Too few verified shards were available to rebuild a group.
  #[error("{present} verified shards, {needed} needed to rebuild the group")]
  NotEnoughShards {
    /// Verified shards found.
    present: usize,
    /// Shards needed.
    needed: usize,
  },
  /// A layout record is malformed or inconsistent.
  #[error("invalid layout record: {0}")]
  Layout(String),
  /// The rebuilt file does not hash to the ContentID of its layout.
  #[error("rebuilt file hashes to {actual}, layout names {expected}")]
  ContentMismatch {
    /// ContentID named by the layout.
    expected: ContentId,
    /// Hash of the rebuilt bytes.
    actual: ContentId,
  },
}

impl From<CborError> for ErasureError {
  fn from(e: CborError) -> Self {
    Self::Layout(e.0)
  }
}
