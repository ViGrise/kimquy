//! The audit protocol: a holder proves it can produce chunks of a shard.
//!
//! One challenge per QUIC stream on [`AUDIT_ALPN`]. A challenge is a
//! deterministic CBOR map of `shard` (`content_id`, `group`, `index`),
//! `chunks` (chunk indices) and `nonce` (16 bytes). The response is a status
//! byte, as in the fetch protocol, followed for a found shard by a map of
//! `nonce`, echoed, and `proofs`: one [`kimquy_content::proof`] chunk proof
//! per index, in order. The auditor checks the proofs against the shard
//! hash in the layout record.

use ciborium::Value;
use kimquy_content::cbor::{
  Fields, MapBuilder, as_array, as_bytes, as_uint, canonical_bytes, decode_canonical,
};
use kimquy_erasure::ShardId;

use crate::NetError;
use crate::protocol::{closed, decode_shard, shard_value};

/// ALPN of the audit protocol, version 1.
pub const AUDIT_ALPN: &[u8] = b"kimquy/audit/1";

/// Most chunks one challenge may name.
pub const MAX_CHUNKS: usize = 16;
/// Length of a challenge nonce.
pub const NONCE_LEN: usize = 16;
/// Largest answer: a proof per chunk of at most a chunk, the length and 64
/// parents, plus the map around them.
pub(crate) const MAX_ANSWER: usize = MAX_CHUNKS * (1024 + 8 + 64 * 64 + 16) + 64;

/// What an auditor asks a holder to prove.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Challenge {
  /// The shard.
  pub shard: ShardId,
  /// Indices of the 1 KiB chunks to prove.
  pub chunks: Vec<u64>,
  /// Fresh randomness the answer echoes.
  pub nonce: [u8; NONCE_LEN],
}

impl Challenge {
  /// Encodes the challenge.
  pub fn encode(&self) -> Result<Vec<u8>, NetError> {
    check_chunks(self.chunks.len())?;
    let chunks = self.chunks.iter().map(|&c| Value::from(c)).collect();
    Ok(canonical_bytes(
      MapBuilder::new()
        .value("shard", shard_value(&self.shard))
        .value("chunks", Value::Array(chunks))
        .bytes("nonce", &self.nonce)
        .build(),
    )?)
  }

  /// Decodes a challenge.
  pub fn decode(bytes: &[u8]) -> Result<Self, NetError> {
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    let shard = decode_shard(fields.take("shard")?)?;
    let chunks = fields
      .array("chunks")?
      .into_iter()
      .map(|v| as_uint(v, "chunk"))
      .collect::<Result<Vec<_>, _>>()?;
    check_chunks(chunks.len())?;
    let nonce = nonce(fields.bytes("nonce")?)?;
    closed(fields)?;
    Ok(Self {
      shard,
      chunks,
      nonce,
    })
  }
}

/// A holder's answer to a [`Challenge`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
  /// The challenge's nonce.
  pub nonce: [u8; NONCE_LEN],
  /// One chunk proof per challenged chunk, in order.
  pub proofs: Vec<Vec<u8>>,
}

impl Answer {
  /// Encodes the answer.
  pub fn encode(&self) -> Result<Vec<u8>, NetError> {
    check_chunks(self.proofs.len())?;
    let proofs = self
      .proofs
      .iter()
      .map(|p| Value::Bytes(p.clone()))
      .collect();
    Ok(canonical_bytes(
      MapBuilder::new()
        .bytes("nonce", &self.nonce)
        .value("proofs", Value::Array(proofs))
        .build(),
    )?)
  }

  /// Decodes an answer.
  pub fn decode(bytes: &[u8]) -> Result<Self, NetError> {
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    let nonce = nonce(fields.bytes("nonce")?)?;
    let proofs = as_array(fields.take("proofs")?, "proofs")?
      .into_iter()
      .map(|v| as_bytes(v, "proof"))
      .collect::<Result<Vec<_>, _>>()?;
    check_chunks(proofs.len())?;
    closed(fields)?;
    Ok(Self { nonce, proofs })
  }
}

fn check_chunks(count: usize) -> Result<(), NetError> {
  if count == 0 || count > MAX_CHUNKS {
    return Err(NetError::Protocol(format!(
      "an audit names 1 to {MAX_CHUNKS} chunks"
    )));
  }
  Ok(())
}

fn nonce(bytes: Vec<u8>) -> Result<[u8; NONCE_LEN], NetError> {
  bytes
    .try_into()
    .map_err(|_| NetError::Protocol(format!("an audit nonce is {NONCE_LEN} bytes")))
}
