//! Content addressing for Kimquy.
//!
//! A file's [`ContentId`] is the BLAKE3 hash of its original bytes. Files
//! that compress well are stored as seekable zstd, and groups are cut from
//! the stored stream. See `docs/design.md`, section 6.
//!
//! The encoding of [`ContentId`] and of the stored stream is versioned by
//! [`FORMAT_VERSION`] and covered by test vectors. Records that are hashed or
//! signed use the deterministic CBOR of [`cbor`].

pub mod cbor;
mod compression;
mod content_id;
mod frames;
mod groups;
pub mod proof;
mod reader;

use std::io;

pub use compression::{
  Codec, CodecChoice, CompressionOptions, Decoded, OriginalWriter, StoredStream,
  decode_stored_stream, prepare_stored_stream,
};
pub use content_id::{ContentId, read_hex, write_hex};
pub use frames::{FrameTable, compress_stored_frame, read_stored_range};
pub use groups::{group_ranges, group_size};
pub use reader::OriginalReader;

/// Size of one block, in bytes (1 MiB). A group holds one block per data shard.
pub const BLOCK_SIZE: usize = 1024 * 1024;

/// Version of the content-addressing format. Bump only with a decision-log entry.
pub const FORMAT_VERSION: u8 = 1;

/// Length of a BLAKE3 digest, in bytes.
pub const HASH_LEN: usize = 32;

/// Errors from preparing or decoding a stored stream.
#[derive(Debug, thiserror::Error)]
pub enum ContentError {
  /// Reading or writing a file failed.
  #[error("I/O error: {0}")]
  Io(#[from] io::Error),
  /// The zstd encoder or decoder reported an error.
  #[error("zstd error: {0}")]
  Zstd(String),
  /// Compression options are out of range.
  #[error("invalid compression options: {0}")]
  InvalidOptions(String),
}
