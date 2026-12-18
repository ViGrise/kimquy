//! The fetch protocol: one request per QUIC stream, answered with a status
//! byte and the bytes asked for.
//!
//! A request is a deterministic CBOR map with one key: `object` (a BLAKE3
//! hash), `shard` (`content_id`, `group`, `index`) or `head` (a CatalogID).
//! The response is a status byte (0 found, 1 not found, 2 error) followed by
//! the bytes, or by a UTF-8 message for an error. The network layer checks
//! objects against their hash; shards are checked against their layout
//! record and heads by the catalog layer.

use ciborium::Value;
use kimquy_content::cbor::{Fields, MapBuilder, canonical_bytes, decode_canonical};
use kimquy_content::{BLOCK_SIZE, ContentId, HASH_LEN};
use kimquy_erasure::ShardId;

use crate::NetError;

/// ALPN of the fetch protocol, version 1.
pub const FETCH_ALPN: &[u8] = b"kimquy/fetch/1";

pub(crate) const MAX_REQUEST: usize = 1024;
const MAX_OBJECT: usize = 64 * 1024 * 1024;
const MAX_SHARD: usize = BLOCK_SIZE + 64;
const MAX_HEAD: usize = 16 * 1024 * 1024;
pub(crate) const MAX_ERROR: usize = 1024;

pub(crate) const FOUND: u8 = 0;
pub(crate) const NOT_FOUND: u8 = 1;
pub(crate) const ERROR: u8 = 2;

/// What a peer is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
  /// Bytes whose BLAKE3 hash is the key: a catalog tree node or a layout record.
  Object([u8; HASH_LEN]),
  /// One shard of a file.
  Shard(ShardId),
  /// What the peer knows of a catalog's headers and branch roots.
  Head([u8; HASH_LEN]),
}

impl Request {
  /// Encodes the request.
  pub fn encode(&self) -> Result<Vec<u8>, NetError> {
    let map = match self {
      Request::Object(hash) => MapBuilder::new().bytes("object", hash),
      Request::Shard(id) => MapBuilder::new().value("shard", shard_value(id)),
      Request::Head(catalog) => MapBuilder::new().bytes("head", catalog),
    };
    Ok(canonical_bytes(map.build())?)
  }

  /// Decodes a request.
  pub fn decode(bytes: &[u8]) -> Result<Self, NetError> {
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    let request = if let Some(hash) = fields.hash_opt("object")? {
      Request::Object(hash)
    } else if let Some(catalog) = fields.hash_opt("head")? {
      Request::Head(catalog)
    } else {
      Request::Shard(decode_shard(fields.take("shard")?)?)
    };
    closed(fields)?;
    Ok(request)
  }

  /// Largest response payload a peer may send for this request.
  pub(crate) fn max_response(&self) -> usize {
    match self {
      Request::Object(_) => MAX_OBJECT,
      Request::Shard(_) => MAX_SHARD,
      Request::Head(_) => MAX_HEAD,
    }
  }
}

/// The CBOR map naming a shard: `content_id`, `group` and `index`.
pub(crate) fn shard_value(id: &ShardId) -> Value {
  MapBuilder::new()
    .bytes("content_id", &id.content_id.0)
    .uint("group", u64::from(id.group))
    .uint("index", u64::from(id.index))
    .build()
}

pub(crate) fn decode_shard(value: Value) -> Result<ShardId, NetError> {
  let mut shard = Fields::new(value)?;
  let narrow = |what: &str| NetError::Protocol(format!("shard {what} is too large"));
  let id = ShardId {
    content_id: ContentId(shard.hash("content_id")?),
    group: u32::try_from(shard.uint("group")?).map_err(|_| narrow("group"))?,
    index: u16::try_from(shard.uint("index")?).map_err(|_| narrow("index"))?,
  };
  closed(shard)?;
  Ok(id)
}

pub(crate) fn closed(fields: Fields) -> Result<(), NetError> {
  if fields.finish()?.is_empty() {
    Ok(())
  } else {
    Err(NetError::Protocol(
      "a request names exactly one thing".into(),
    ))
  }
}
