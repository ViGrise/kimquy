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
mod frames;
mod groups;
pub mod proof;

use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

pub use compression::{
  Codec, CodecChoice, CompressionOptions, Decoded, OriginalWriter, StoredStream,
  decode_stored_stream, prepare_stored_stream,
};
pub use frames::{FrameTable, read_stored_range};
pub use groups::{group_ranges, group_size};

/// Size of one block, in bytes (1 MiB). A group holds one block per data shard.
pub const BLOCK_SIZE: usize = 1024 * 1024;

/// Version of the content-addressing format. Bump only with a decision-log entry.
pub const FORMAT_VERSION: u8 = 1;

/// Length of a BLAKE3 digest, in bytes.
pub const HASH_LEN: usize = 32;

/// Identifier of a whole file: the BLAKE3 hash of its original bytes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ContentId(pub [u8; HASH_LEN]);

impl ContentId {
  /// Hashes everything `reader` yields.
  pub fn of_reader(reader: impl Read) -> io::Result<Self> {
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(reader)?;
    Ok(Self(*hasher.finalize().as_bytes()))
  }

  /// Hashes the file at `path`.
  pub fn of_file(path: &Path) -> io::Result<Self> {
    Self::of_reader(File::open(path)?)
  }
}

impl fmt::Display for ContentId {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write_hex(f, &self.0)
  }
}

impl fmt::Debug for ContentId {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "ContentId(")?;
    write_hex(f, &self.0)?;
    write!(f, ")")
  }
}

/// Reads a 32-byte hash written as 64 hexadecimal digits.
pub fn read_hex(text: &str) -> Option<[u8; HASH_LEN]> {
  if text.len() != 2 * HASH_LEN || !text.is_ascii() {
    return None;
  }
  let mut bytes = [0; HASH_LEN];
  for (i, byte) in bytes.iter_mut().enumerate() {
    *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
  }
  Some(bytes)
}

impl std::str::FromStr for ContentId {
  type Err = String;

  fn from_str(text: &str) -> Result<Self, String> {
    read_hex(text)
      .map(Self)
      .ok_or_else(|| format!("{text:?} is not a ContentID"))
  }
}

/// Writes `bytes` as lowercase hexadecimal.
pub fn write_hex(f: &mut impl fmt::Write, bytes: &[u8]) -> fmt::Result {
  for b in bytes {
    write!(f, "{b:02x}")?;
  }
  Ok(())
}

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

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn content_id_displays_as_hex() {
    let id = ContentId([0xab; HASH_LEN]);
    assert_eq!(id.to_string(), "ab".repeat(HASH_LEN));
  }
}
