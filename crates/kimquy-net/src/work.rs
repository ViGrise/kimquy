//! The work protocol: a reader of a busy holder pays with computation for a
//! place in the readers' queue.
//!
//! Keys cost a reader almost nothing, so limits per peer alone do not stop
//! one reader with many keys from taking every place. One message per QUIC
//! stream on [`WORK_ALPN`], a deterministic CBOR map with one key: `ask`
//! for an offer, or `proof` with an [`Offer`] and the nonce that solves it.
//! The answer is a status byte, as in the fetch protocol: an ask finds an
//! offer while the holder wants work, and a proof is found when the holder
//! took it.

use ciborium::Value;
use kimquy_content::cbor::{Fields, MapBuilder, canonical_bytes, decode_canonical};

use crate::NetError;
use crate::dht::leading_zero_bits;
use crate::protocol::closed;

/// ALPN of the work protocol, version 1.
pub const WORK_ALPN: &[u8] = b"kimquy/work/1";

/// Most zero bits a reader works for, about 67 million hashes.
pub const MAX_WORK_BITS: u32 = 26;

/// Highest `serve.work_bits`: a longer queue asks for up to
/// [`QUEUE_BITS`] more.
pub const MAX_BASE_BITS: u32 = MAX_WORK_BITS - QUEUE_BITS;
pub(crate) const QUEUE_BITS: u32 = 6;

/// Largest offer.
pub(crate) const MAX_OFFER: usize = 256;

const WORK_CONTEXT: &str = "kimquy-reader-work-v1";

/// What a holder asks a reader to solve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
  /// Names the reader, the time and the holder's count of its proofs, in a
  /// form only the holder can make.
  pub challenge: [u8; 32],
  /// Minutes since the Unix epoch when the offer was made.
  pub minute: u64,
  /// Zero bits the solution starts with.
  pub bits: u32,
}

impl Offer {
  fn value(&self) -> Value {
    MapBuilder::new()
      .bytes("challenge", &self.challenge)
      .uint("minute", self.minute)
      .uint("bits", u64::from(self.bits))
      .build()
  }

  fn read(value: Value) -> Result<Self, NetError> {
    let mut fields = Fields::new(value)?;
    let offer = Self {
      challenge: fields.hash("challenge")?,
      minute: fields.uint("minute")?,
      bits: u32::try_from(fields.uint("bits")?)
        .map_err(|_| NetError::Protocol("too many work bits".into()))?,
    };
    closed(fields)?;
    Ok(offer)
  }

  /// Encodes the offer.
  pub fn encode(&self) -> Result<Vec<u8>, NetError> {
    Ok(canonical_bytes(self.value())?)
  }

  /// Decodes an offer.
  pub fn decode(bytes: &[u8]) -> Result<Self, NetError> {
    Self::read(decode_canonical(bytes)?)
  }

  /// Whether `nonce` solves the offer for the reader `public_key`.
  pub fn solved_by(&self, public_key: &[u8; 32], nonce: u64) -> bool {
    let mut hasher = blake3::Hasher::new_derive_key(WORK_CONTEXT);
    hasher.update(&self.challenge);
    hasher.update(public_key);
    hasher.update(&nonce.to_le_bytes());
    leading_zero_bits(hasher.finalize().as_bytes()) >= self.bits
  }

  /// The lowest nonce that solves the offer for `public_key`, which costs
  /// about 2^`bits` hashes; `None` when it asks for more than
  /// [`MAX_WORK_BITS`].
  pub fn solve(&self, public_key: &[u8; 32]) -> Option<u64> {
    if self.bits > MAX_WORK_BITS {
      return None;
    }
    (0..).find(|nonce| self.solved_by(public_key, *nonce))
  }
}

/// A message of a reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkMessage {
  /// Asks whether the holder wants work, and which.
  Ask,
  /// Solves an offer.
  Proof(Offer, u64),
}

impl WorkMessage {
  /// Encodes the message.
  pub fn encode(&self) -> Result<Vec<u8>, NetError> {
    let map = match self {
      Self::Ask => MapBuilder::new().bool("ask", true),
      Self::Proof(offer, nonce) => MapBuilder::new().value(
        "proof",
        MapBuilder::new()
          .value("offer", offer.value())
          .uint("nonce", *nonce)
          .build(),
      ),
    };
    Ok(canonical_bytes(map.build())?)
  }

  /// Decodes a message.
  pub fn decode(bytes: &[u8]) -> Result<Self, NetError> {
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    let message = match fields.take_opt("proof") {
      Some(proof) => {
        let mut proof = Fields::new(proof)?;
        let offer = Offer::read(proof.take("offer")?)?;
        let nonce = proof.uint("nonce")?;
        closed(proof)?;
        Self::Proof(offer, nonce)
      }
      None if fields.bool_opt("ask")? == Some(true) => Self::Ask,
      None => return Err(NetError::Protocol("unknown work message".into())),
    };
    closed(fields)?;
    Ok(message)
  }
}
