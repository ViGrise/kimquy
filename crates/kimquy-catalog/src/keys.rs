//! Catalog identifiers, public keys and domain-separated signatures.

use std::fmt;

use ciborium::Value;
use ed25519_dalek::{Signature, Signer, VerifyingKey};
use kimquy_content::cbor::canonical_bytes;
use kimquy_content::{HASH_LEN, write_hex};

use crate::CatalogError;

pub use ed25519_dalek::SigningKey;

/// Length of an Ed25519 signature, in bytes.
pub(crate) const SIGNATURE_LEN: usize = 64;

/// Identifier of a catalog: the BLAKE3 hash of its genesis, which names the
/// first owner key and the first recovery key hash. It stays the same when
/// keys change.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CatalogId(pub [u8; HASH_LEN]);

impl std::str::FromStr for CatalogId {
  type Err = CatalogError;

  /// Reads a CatalogID written as 64 hexadecimal digits.
  fn from_str(text: &str) -> Result<Self, CatalogError> {
    let bad = || CatalogError::Invalid(format!("{text:?} is not a CatalogID"));
    if text.len() != 2 * HASH_LEN || !text.is_ascii() {
      return Err(bad());
    }
    let mut id = [0; HASH_LEN];
    for (i, byte) in id.iter_mut().enumerate() {
      *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).map_err(|_| bad())?;
    }
    Ok(Self(id))
  }
}

/// An Ed25519 public key, as it appears in catalog records.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PublicKey(pub [u8; 32]);

impl PublicKey {
  /// The public key of `key`.
  pub fn of(key: &SigningKey) -> Self {
    Self(key.verifying_key().to_bytes())
  }

  /// BLAKE3 hash of the key, as recovery keys are named before use.
  pub fn hash(&self) -> [u8; HASH_LEN] {
    *blake3::hash(&self.0).as_bytes()
  }

  /// Checks `signature` over `domain` followed by the deterministic encoding of
  /// `unsigned`. Uses strict verification, which refuses weak keys and
  /// malleable signatures.
  pub(crate) fn verify(
    &self,
    domain: &'static str,
    unsigned: Value,
    signature: &[u8],
  ) -> Result<(), CatalogError> {
    let bad = || CatalogError::Signature(domain);
    let key = VerifyingKey::from_bytes(&self.0).map_err(|_| bad())?;
    let signature = Signature::from_slice(signature).map_err(|_| bad())?;
    key
      .verify_strict(&signed_message(domain, unsigned)?, &signature)
      .map_err(|_| bad())
  }
}

/// Signs `domain` followed by the deterministic encoding of `unsigned`. The
/// domain prefix keeps a signature on one kind of record from being valid on
/// another.
pub(crate) fn sign(
  key: &SigningKey,
  domain: &'static str,
  unsigned: Value,
) -> Result<Vec<u8>, CatalogError> {
  Ok(
    key
      .sign(&signed_message(domain, unsigned)?)
      .to_bytes()
      .to_vec(),
  )
}

fn signed_message(domain: &'static str, unsigned: Value) -> Result<Vec<u8>, CatalogError> {
  let mut message = domain.as_bytes().to_vec();
  message.extend(canonical_bytes(unsigned)?);
  Ok(message)
}

macro_rules! hex_display {
  ($name:ident) => {
    impl fmt::Display for $name {
      fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_hex(f, &self.0)
      }
    }

    impl fmt::Debug for $name {
      fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, concat!(stringify!($name), "("))?;
        write_hex(f, &self.0)?;
        write!(f, ")")
      }
    }
  };
}

hex_display!(CatalogId);
hex_display!(PublicKey);
