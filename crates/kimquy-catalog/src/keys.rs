//! Catalog identifiers, keys and signatures.
//!
//! Catalog keys are Composite ML-DSA keys of RFC 10073, in the combination
//! `id-MLDSA65-Ed25519-SHA512`: a signature holds as long as either ML-DSA or
//! Ed25519 does. The construction binds a context, which keeps a signature on
//! one kind of structure from being valid on another.

use std::fmt;

use aws_lc_rs::digest::{SHA512, digest};
use aws_lc_rs::signature::{
  ML_DSA_65, ML_DSA_65_SIGNING, ParsedPublicKey, PqdsaKeyPair, PqdsaVerifier,
};
use ciborium::Value;
use ed25519_dalek::{Signature, Signer, VerifyingKey};
use kimquy_content::cbor::{Fields, canonical_bytes};
use kimquy_content::{HASH_LEN, read_hex, write_hex};

use crate::CatalogError;

const ML_DSA_KEY_LEN: usize = 1952;
const ML_DSA_SIGNATURE_LEN: usize = 3309;
const ED25519_KEY_LEN: usize = 32;
/// Length of the ML-DSA seed and of the Ed25519 secret key.
const SEED_LEN: usize = 32;
/// Length of an encoded public key, in bytes.
pub const PUBLIC_KEY_LEN: usize = ML_DSA_KEY_LEN + ED25519_KEY_LEN;
/// Length of an encoded secret key, in bytes.
pub const SECRET_KEY_LEN: usize = 2 * SEED_LEN;
/// Length of a signature, in bytes.
pub(crate) const SIGNATURE_LEN: usize = ML_DSA_SIGNATURE_LEN + 64;

/// The prefix and the label RFC 10073 puts before every signed message.
const PREFIX: &[u8] = b"CompositeAlgorithmSignatures2025";
const LABEL: &[u8] = b"COMPSIG-MLDSA65-Ed25519-SHA512";

/// Identifier of a catalog: the BLAKE3 hash of its genesis, which names the
/// first owner key and the first recovery key by their hashes. It stays the
/// same when keys change.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CatalogId(pub [u8; HASH_LEN]);

/// The BLAKE3 hash of a [`PublicKey`], which names the key wherever the key
/// itself is not needed to check a signature.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeyId(pub [u8; HASH_LEN]);

/// A public key, as it appears beside the signatures it checks: the ML-DSA-65
/// key followed by the Ed25519 key.
#[derive(Clone, PartialEq, Eq)]
pub struct PublicKey(Box<[u8; PUBLIC_KEY_LEN]>);

impl PublicKey {
  /// The public key of `key`.
  pub fn of(key: &SigningKey) -> Self {
    key.public.clone()
  }

  /// The hash that names this key.
  pub fn id(&self) -> KeyId {
    KeyId(*blake3::hash(&self.0[..]).as_bytes())
  }

  /// The owner field of a header that is not signed yet.
  pub(crate) fn unset() -> Self {
    Self(Box::new([0; PUBLIC_KEY_LEN]))
  }

  pub(crate) fn as_bytes(&self) -> &[u8] {
    &self.0[..]
  }

  /// Takes the public key under `name` from a structure.
  pub(crate) fn take(fields: &mut Fields, name: &str) -> Result<Self, CatalogError> {
    let bytes: Box<[u8; PUBLIC_KEY_LEN]> = fields
      .bytes(name)?
      .try_into()
      .map_err(|_| CatalogError::Invalid(format!("{name} is not a public key")))?;
    Ok(Self(bytes))
  }

  /// Checks `signature` over the deterministic encoding of `unsigned` in the
  /// context `domain`. Both parts must hold.
  pub(crate) fn verify(
    &self,
    domain: &'static str,
    unsigned: Value,
    signature: &[u8],
  ) -> Result<(), CatalogError> {
    let message = canonical_bytes(unsigned)?;
    if self.holds(&message, domain.as_bytes(), signature) {
      Ok(())
    } else {
      Err(CatalogError::Signature(domain))
    }
  }

  /// `Composite-ML-DSA.Verify` of RFC 10073. The Ed25519 part uses strict
  /// verification, which refuses weak keys and malleable signatures.
  fn holds(&self, message: &[u8], context: &[u8], signature: &[u8]) -> bool {
    let checked = || {
      let (ml_dsa_key, ed25519_key) = self.0.split_at(ML_DSA_KEY_LEN);
      let (ml_dsa, ed25519) = signature.split_at_checked(ML_DSA_SIGNATURE_LEN)?;
      let ed25519 = Signature::from_slice(ed25519).ok()?;
      let representative = representative(message, context)?;
      let ed25519_key = VerifyingKey::from_bytes(ed25519_key.try_into().ok()?).ok()?;
      let ml_dsa_key = ParsedPublicKey::new(&ML_DSA_65, ml_dsa_key).ok()?;
      PqdsaVerifier::new(&ml_dsa_key)
        .ok()?
        .verify_with_context(&representative, LABEL, ml_dsa)
        .ok()?;
      ed25519_key.verify_strict(&representative, &ed25519).ok()
    };
    checked().is_some()
  }
}

/// A secret key. Both parts are made for this key alone: RFC 10073 forbids a
/// part that is also used by itself or in another key.
pub struct SigningKey {
  secret: [u8; SECRET_KEY_LEN],
  ml_dsa: PqdsaKeyPair,
  ed25519: ed25519_dalek::SigningKey,
  public: PublicKey,
}

impl SigningKey {
  /// A new key from the operating system's random source.
  pub fn generate() -> Result<Self, CatalogError> {
    let mut secret = [0; SECRET_KEY_LEN];
    aws_lc_rs::rand::fill(&mut secret)
      .map_err(|_| CatalogError::Key("the system gives no random numbers"))?;
    Self::from_bytes(&secret)
  }

  /// Reads a key as [`SigningKey::to_bytes`] writes it: the ML-DSA seed
  /// followed by the Ed25519 secret key.
  pub fn from_bytes(secret: &[u8; SECRET_KEY_LEN]) -> Result<Self, CatalogError> {
    use aws_lc_rs::signature::KeyPair;
    let unusable = || CatalogError::Key("the secret key cannot be used");
    let (seed, ed25519) = secret.split_at(SEED_LEN);
    let ml_dsa = PqdsaKeyPair::from_seed(&ML_DSA_65_SIGNING, seed).map_err(|_| unusable())?;
    let ed25519 = ed25519_dalek::SigningKey::try_from(ed25519).map_err(|_| unusable())?;
    let public = [
      ml_dsa.public_key().as_ref(),
      ed25519.verifying_key().as_bytes(),
    ]
    .concat();
    Ok(Self {
      secret: *secret,
      ml_dsa,
      ed25519,
      public: PublicKey(public.try_into().map_err(|_| unusable())?),
    })
  }

  /// The secret key, to keep in a file only its owner reads.
  pub fn to_bytes(&self) -> [u8; SECRET_KEY_LEN] {
    self.secret
  }

  /// `Composite-ML-DSA.Sign` of RFC 10073.
  fn sign(&self, message: &[u8], context: &[u8]) -> Result<Vec<u8>, CatalogError> {
    let failed = || CatalogError::Key("signing failed");
    let representative = representative(message, context).ok_or_else(failed)?;
    let mut signature = vec![0; ML_DSA_SIGNATURE_LEN];
    self
      .ml_dsa
      .sign_with_context(&representative, LABEL, &mut signature)
      .map_err(|_| failed())?;
    signature.extend(self.ed25519.sign(&representative).to_bytes());
    Ok(signature)
  }
}

/// The message representative `M'` of RFC 10073, which both parts sign.
/// `None` when the context is longer than 255 bytes.
fn representative(message: &[u8], context: &[u8]) -> Option<Vec<u8>> {
  let length = u8::try_from(context.len()).ok()?;
  Some(
    [
      PREFIX,
      LABEL,
      &[length],
      context,
      digest(&SHA512, message).as_ref(),
    ]
    .concat(),
  )
}

/// Signs the deterministic encoding of `unsigned` in the context `domain`.
pub(crate) fn sign(
  key: &SigningKey,
  domain: &'static str,
  unsigned: Value,
) -> Result<Vec<u8>, CatalogError> {
  key.sign(&canonical_bytes(unsigned)?, domain.as_bytes())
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

macro_rules! hex_parse {
  ($name:ident, $what:literal) => {
    impl std::str::FromStr for $name {
      type Err = CatalogError;

      /// Reads an identifier written as 64 hexadecimal digits.
      fn from_str(text: &str) -> Result<Self, CatalogError> {
        read_hex(text)
          .map(Self)
          .ok_or_else(|| CatalogError::Invalid(format!("{text:?} is not a {}", $what)))
      }
    }
  };
}

hex_display!(CatalogId);
hex_display!(KeyId);
hex_parse!(CatalogId, "CatalogID");
hex_parse!(KeyId, "KeyID");

impl fmt::Debug for PublicKey {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "PublicKey({})", self.id())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  type TestResult = Result<(), Box<dyn std::error::Error>>;

  fn bytes(vector: &serde_json::Value, name: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let text = vector[name].as_str().ok_or(name.to_string())?;
    (0..text.len())
      .step_by(2)
      .map(|i| Ok(u8::from_str_radix(&text[i..i + 2], 16)?))
      .collect()
  }

  #[test]
  fn keys_and_signatures_are_those_of_rfc_10073() -> TestResult {
    let vector: serde_json::Value = serde_json::from_str(include_str!(
      "../../../tests/vectors/composite-mldsa65-ed25519.json"
    ))?;
    let secret = bytes(&vector, "secret_key")?;
    let key = SigningKey::from_bytes(secret.as_slice().try_into()?)?;
    let public = PublicKey::of(&key);
    assert_eq!(public.as_bytes(), bytes(&vector, "public_key")?);

    let message = bytes(&vector, "message")?;
    let context = bytes(&vector, "context")?;
    let plain = bytes(&vector, "signature")?;
    let bound = bytes(&vector, "signature_with_context")?;
    assert!(public.holds(&message, b"", &plain));
    assert!(public.holds(&message, &context, &bound));
    assert!(!public.holds(&message, b"", &bound));
    assert!(public.holds(&message, &context, &key.sign(&message, &context)?));
    Ok(())
  }

  #[test]
  fn a_signature_needs_both_parts() -> TestResult {
    let key = SigningKey::from_bytes(&[1; SECRET_KEY_LEN])?;
    let other = SigningKey::from_bytes(&[2; SECRET_KEY_LEN])?;
    let public = PublicKey::of(&key);
    let good = key.sign(b"message", b"context")?;
    let forged = other.sign(b"message", b"context")?;
    assert!(public.holds(b"message", b"context", &good));
    let (ml_dsa, ed25519) = good.split_at(ML_DSA_SIGNATURE_LEN);
    let (forged_ml_dsa, forged_ed25519) = forged.split_at(ML_DSA_SIGNATURE_LEN);
    for signature in [
      [ml_dsa, forged_ed25519].concat(),
      [forged_ml_dsa, ed25519].concat(),
      ml_dsa.to_vec(),
      ed25519.to_vec(),
      [&good[..], &[0]].concat(),
    ] {
      assert!(!public.holds(b"message", b"context", &signature));
    }
    Ok(())
  }
}
