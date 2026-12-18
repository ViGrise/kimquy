//! The ContentID of a file and hexadecimal helpers for hashes.

use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use crate::HASH_LEN;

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

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn content_id_displays_as_hex() {
    let id = ContentId([0xab; HASH_LEN]);
    assert_eq!(id.to_string(), "ab".repeat(HASH_LEN));
  }
}
