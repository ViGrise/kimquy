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
