//! Signed ratings: the holders a node has audited, and since when each has
//! passed, signed with the node's key.
//!
//! Ratings count only with nodes whose operators named the signer, so keys
//! that praise each other gain nothing. They name holders in good standing
//! alone: a list of bad ones would let a signer harm others. One request
//! per QUIC stream on [`RATINGS_ALPN`], the closed CBOR map
//! `{ratings: true}`; the answer is a status byte, as in the fetch protocol,
//! and the signed ratings of the node asked.

use std::collections::BTreeMap;

use ciborium::Value;
use iroh::SecretKey;
use kimquy_content::cbor::{Fields, MapBuilder, canonical_bytes, decode_canonical};

use crate::NetError;
use crate::dht::{check, closed, signature, signed, verify};

/// ALPN of the ratings protocol, version 1.
pub const RATINGS_ALPN: &[u8] = b"kimquy/ratings/1";

/// Most holders in one list of ratings.
pub const MAX_RATINGS: usize = 4096;

/// Seconds after which ratings no longer count.
pub const RATINGS_TTL: u64 = 7 * 24 * 60 * 60;

/// Seconds the clock of a signer may be ahead.
const MAX_SKEW: u64 = 10 * 60;

/// Largest encoded ratings: a key and a time per holder, and the map around them.
pub(crate) const MAX_ENCODED: usize = MAX_RATINGS * 80 + 1024;

const RATINGS_DOMAIN: &str = "kimquy-ratings-v1";

/// What one node says of the holders it audits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ratings {
  /// The public key of the node that signed them.
  pub signer: [u8; 32],
  /// When they were signed, in seconds since the Unix epoch.
  pub time: u64,
  /// The public key of each holder, and since when it has passed the
  /// signer's audits without losing standing.
  pub holders: BTreeMap<[u8; 32], u64>,
  signature: [u8; 64],
}

impl Ratings {
  /// Signs ratings for the node holding `secret`. Of more than
  /// [`MAX_RATINGS`] holders, those that passed for longest are kept.
  pub fn sign(
    secret: &SecretKey,
    holders: BTreeMap<[u8; 32], u64>,
    time: u64,
  ) -> Result<Self, NetError> {
    let mut kept: Vec<([u8; 32], u64)> = holders.into_iter().collect();
    kept.sort_by_key(|(holder, since)| (*since, *holder));
    kept.truncate(MAX_RATINGS);
    let mut ratings = Self {
      signer: *secret.public().as_bytes(),
      time,
      holders: kept.into_iter().collect(),
      signature: [0; 64],
    };
    ratings.signature = secret
      .sign(&signed(RATINGS_DOMAIN, ratings.unsigned())?)
      .to_bytes();
    Ok(ratings)
  }

  fn unsigned(&self) -> MapBuilder {
    let holders = self
      .holders
      .iter()
      .map(|(holder, since)| Value::Array(vec![Value::Bytes(holder.to_vec()), Value::from(*since)]))
      .collect();
    MapBuilder::new()
      .bytes("signer", &self.signer)
      .uint("time", self.time)
      .value("holders", Value::Array(holders))
  }

  /// Encodes the signed ratings.
  pub fn encode(&self) -> Result<Vec<u8>, NetError> {
    Ok(canonical_bytes(
      self.unsigned().bytes("signature", &self.signature).build(),
    )?)
  }

  /// Decodes ratings and checks their limits and signature.
  pub fn decode(bytes: &[u8]) -> Result<Self, NetError> {
    check(bytes.len() <= MAX_ENCODED, "ratings are too large")?;
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    let signer = fields.hash("signer")?;
    let time = fields.uint("time")?;
    let listed = fields.array("holders")?;
    check(listed.len() <= MAX_RATINGS, "ratings name too many holders")?;
    let mut holders = BTreeMap::new();
    for pair in listed {
      let (holder, since) = rating(pair)
        .ok_or_else(|| NetError::Protocol("a rating is a public key and a time".into()))?;
      check(since <= time, "a rating starts after it was signed")?;
      // Ascending keys give one list one encoding.
      check(
        holders
          .last_key_value()
          .is_none_or(|(last, _)| *last < holder),
        "ratings are not in order",
      )?;
      holders.insert(holder, since);
    }
    let signature = signature(fields.bytes("signature")?)?;
    closed(fields)?;
    let ratings = Self {
      signer,
      time,
      holders,
      signature,
    };
    verify(&signer, RATINGS_DOMAIN, ratings.unsigned(), &signature)?;
    Ok(ratings)
  }

  /// Whether the ratings count at `now`.
  pub fn is_current(&self, now: u64) -> bool {
    self.time <= now + MAX_SKEW && self.time + RATINGS_TTL > now
  }

  /// Since when `holder` has passed the signer's audits. A signer's word
  /// about itself does not count.
  pub fn since(&self, holder: &[u8; 32]) -> Option<u64> {
    (*holder != self.signer)
      .then(|| self.holders.get(holder).copied())
      .flatten()
  }
}

fn rating(pair: Value) -> Option<([u8; 32], u64)> {
  let Value::Array(pair) = pair else {
    return None;
  };
  let [Value::Bytes(holder), Value::Integer(since)] = <[Value; 2]>::try_from(pair).ok()? else {
    return None;
  };
  Some((holder.try_into().ok()?, u64::try_from(since).ok()?))
}

/// The request for a node's ratings.
pub fn encode_request() -> Result<Vec<u8>, NetError> {
  Ok(canonical_bytes(
    MapBuilder::new().bool("ratings", true).build(),
  )?)
}

/// Checks a request for a node's ratings.
pub(crate) fn decode_request(bytes: &[u8]) -> Result<(), NetError> {
  let mut fields = Fields::new(decode_canonical(bytes)?)?;
  check(
    fields.bool_opt("ratings")? == Some(true),
    "unknown ratings request",
  )?;
  closed(fields)
}
