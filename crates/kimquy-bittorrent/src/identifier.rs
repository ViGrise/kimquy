//! Parsing of `btih` source identifiers.

use kimquy_sources::SourceError;

/// An infohash, and the path of a file inside the torrent when it names one.
pub(crate) struct Identifier {
  pub(crate) infohash: String,
  pub(crate) path: Option<String>,
}

pub(crate) fn identifier(text: &str) -> Result<Identifier, SourceError> {
  let (infohash, path) = match text.split_once('/') {
    Some((hash, path)) if !path.is_empty() => (hash, Some(path.to_string())),
    Some(_) => return Err(SourceError::Identifier(text.into())),
    None => (text, None),
  };
  if infohash.len() != 40 || !infohash.bytes().all(|b| b.is_ascii_hexdigit()) {
    return Err(SourceError::Identifier(text.into()));
  }
  Ok(Identifier {
    infohash: infohash.to_ascii_lowercase(),
    path,
  })
}

/// The infohash that a `btih` identifier names, with or without the path of
/// a file.
pub fn infohash_of(identifier: &str) -> Option<[u8; 20]> {
  let hex = identifier.split('/').next()?;
  let mut infohash = [0; 20];
  if hex.len() != 40 {
    return None;
  }
  for (byte, digits) in infohash.iter_mut().zip(hex.as_bytes().chunks(2)) {
    *byte = u8::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()?;
  }
  Some(infohash)
}
