//! What a node says of itself: a name its operator chose.
//!
//! Nobody checks a name, and any node may take any, so it is shown beside
//! the public key and decides nothing. One request per QUIC stream on
//! [`PROFILE_ALPN`], the closed CBOR map `{profile: true}`; the answer is a
//! status byte, as in the fetch protocol, and the node's [`Profile`]. The
//! connection proves who answers, so a profile carries no signature.

use kimquy_content::cbor::{Fields, MapBuilder, canonical_bytes, decode_canonical};

use crate::NetError;
use crate::dht::{check, closed};

/// ALPN of the profile protocol, version 1.
pub const PROFILE_ALPN: &[u8] = b"kimquy/profile/1";

/// Most characters of a name.
pub const MAX_NAME: usize = 64;

/// Largest encoded profile, with room for extensions.
pub(crate) const MAX_PROFILE: usize = 2048;

/// What a node says of itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
  /// The name its operator chose.
  pub name: String,
}

/// Whether `c` shows nothing, or changes how the text around it shows, so
/// that a name could look like another one.
fn is_deceptive(c: char) -> bool {
  c.is_control()
    || matches!(
      c,
      '\u{ad}'
        | '\u{34f}'
        | '\u{61c}'
        | '\u{115f}'..='\u{1160}'
        | '\u{17b4}'..='\u{17b5}'
        | '\u{180b}'..='\u{180f}'
        | '\u{200b}'..='\u{200f}'
        | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}'
        | '\u{3164}'
        | '\u{fe00}'..='\u{fe0f}'
        | '\u{feff}'
        | '\u{ffa0}'
        | '\u{fff0}'..='\u{fffb}'
        | '\u{e0000}'..='\u{e0fff}'
    )
}

/// Refuses a name that is empty, longer than [`MAX_NAME`] characters, starts
/// or ends with a space, or holds characters that are not seen.
pub fn check_name(name: &str) -> Result<(), NetError> {
  check(!name.is_empty(), "a name is empty")?;
  check(
    name.chars().count() <= MAX_NAME,
    "a name has more than 64 characters",
  )?;
  check(name.trim() == name, "a name starts or ends with a space")?;
  check(
    !name.chars().any(is_deceptive),
    "a name holds characters that are not seen",
  )
}

impl Profile {
  /// Encodes the profile after checking it.
  pub fn encode(&self) -> Result<Vec<u8>, NetError> {
    check_name(&self.name)?;
    Ok(canonical_bytes(
      MapBuilder::new().text("name", &self.name).build(),
    )?)
  }

  /// Decodes a profile and checks it. Extensions are passed over.
  pub fn decode(bytes: &[u8]) -> Result<Self, NetError> {
    check(bytes.len() <= MAX_PROFILE, "a profile is too large")?;
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    let name = fields.text("name")?;
    fields.finish()?;
    check_name(&name)?;
    Ok(Self { name })
  }
}

/// The request for a node's profile.
pub fn encode_request() -> Result<Vec<u8>, NetError> {
  Ok(canonical_bytes(
    MapBuilder::new().bool("profile", true).build(),
  )?)
}

/// Checks a request for a node's profile.
pub(crate) fn decode_request(bytes: &[u8]) -> Result<(), NetError> {
  let mut fields = Fields::new(decode_canonical(bytes)?)?;
  check(
    fields.bool_opt("profile")? == Some(true),
    "unknown profile request",
  )?;
  closed(fields)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_name_cannot_hide_what_it_is() {
    for name in ["Thư viện Đà Nẵng", "図書館 3", "Bibliothèque №7"] {
      assert!(check_name(name).is_ok(), "{name}");
    }
    let longest = "ệ".repeat(MAX_NAME);
    assert!(check_name(&longest).is_ok());
    assert!(check_name(&format!("{longest}n")).is_err());
    for name in [
      "",
      " Library",
      "Library\n",
      "Lib\u{200b}rary",
      "\u{202e}yrarbiL",
      "Library\u{3164}",
      "\u{1b}[31mLibrary",
    ] {
      assert!(check_name(name).is_err(), "{name:?}");
    }
  }
}
