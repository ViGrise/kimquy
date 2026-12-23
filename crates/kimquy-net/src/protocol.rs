//! The fetch protocol: one request per QUIC stream, answered with a status
//! byte and the bytes asked for.
//!
//! A request is a deterministic CBOR map that names one thing: `object` (a
//! BLAKE3 hash), `shard` (`content_id`, `group`, `index`), `head` (a
//! CatalogID) or `held` (a ContentID). Objects and lists of held shards grow
//! with the file, so they come in parts: `from` is the first byte or group
//! asked for. An object part of fewer than [`OBJECT_PART`] bytes is the last.
//! The answer to `held` is a CBOR map: `runs`, an array of `[first group,
//! group count, indices]` in ascending order, where `indices` is a bitmap of
//! the shards the peer can serve of each of those groups, and `next`, the
//! first group of the next part, if there is one.
//! The response is a status byte (0 found, 1 not found, 2 error) followed by
//! the bytes, or by a UTF-8 message for an error. The network layer checks
//! objects against their hash; shards are checked against their layout
//! record and heads by the catalog layer.

use ciborium::Value;
use kimquy_content::cbor::{
  Fields, MapBuilder, as_array, as_bytes, as_uint, canonical_bytes, decode_canonical,
};
use kimquy_content::{BlockSize, ContentId, HASH_LEN};
use kimquy_erasure::{HeldRun, HeldShards, ShardId};

use crate::NetError;

/// ALPN of the fetch protocol, version 2.
pub const FETCH_ALPN: &[u8] = b"kimquy/fetch/2";

pub(crate) const MAX_REQUEST: usize = 1024;
/// Bytes in every part of an object but the last.
pub const OBJECT_PART: usize = 1024 * 1024;
pub(crate) const MAX_SHARD: usize = BlockSize::MAX.bytes() + 64;
const MAX_HEAD: usize = 16 * 1024 * 1024;
/// Bytes after which a list of held shards goes on in another part.
const HELD_PART: usize = 1024 * 1024;
const MAX_HELD: usize = 2 * HELD_PART;
pub(crate) const MAX_ERROR: usize = 1024;

pub(crate) const FOUND: u8 = 0;
pub(crate) const NOT_FOUND: u8 = 1;
pub(crate) const ERROR: u8 = 2;

/// What a peer is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
  /// A part, from a byte on, of the bytes whose BLAKE3 hash is the key: a
  /// catalog tree node or a layout record.
  Object([u8; HASH_LEN], u64),
  /// One shard of a file.
  Shard(ShardId),
  /// What the peer knows of a catalog's headers and branch roots.
  Head([u8; HASH_LEN]),
  /// Which shards of a file the peer can serve, from a group on.
  Held([u8; HASH_LEN], u32),
}

impl Request {
  /// Encodes the request.
  pub fn encode(&self) -> Result<Vec<u8>, NetError> {
    let map = match self {
      Request::Object(hash, from) => MapBuilder::new().bytes("object", hash).uint("from", *from),
      Request::Shard(id) => MapBuilder::new().value("shard", shard_value(id)),
      Request::Head(catalog) => MapBuilder::new().bytes("head", catalog),
      Request::Held(content, from) => MapBuilder::new()
        .bytes("held", content)
        .uint("from", u64::from(*from)),
    };
    Ok(canonical_bytes(map.build())?)
  }

  /// Decodes a request.
  pub fn decode(bytes: &[u8]) -> Result<Self, NetError> {
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    let request = if let Some(hash) = fields.hash_opt("object")? {
      Request::Object(hash, fields.uint("from")?)
    } else if let Some(catalog) = fields.hash_opt("head")? {
      Request::Head(catalog)
    } else if let Some(content) = fields.hash_opt("held")? {
      let from = u32::try_from(fields.uint("from")?);
      let from = from.map_err(|_| NetError::Protocol("the group is too large".into()))?;
      Request::Held(content, from)
    } else {
      Request::Shard(decode_shard(fields.take("shard")?)?)
    };
    closed(fields)?;
    Ok(request)
  }

  /// Largest response payload a peer may send for this request.
  pub(crate) fn max_response(&self) -> usize {
    match self {
      Request::Object(..) => OBJECT_PART,
      Request::Shard(_) => MAX_SHARD,
      Request::Head(_) => MAX_HEAD,
      Request::Held(..) => MAX_HELD,
    }
  }
}

/// Encodes the answer to [`Request::Held`], as much of it as one part takes.
pub fn encode_held(mut held: HeldShards) -> Result<Vec<u8>, NetError> {
  let mut size = 0;
  let next = held.runs().iter().find_map(|run| {
    // The group, the count and what frames the bitmap take up to 15 bytes.
    size += 15 + bitmap(&run.indices).len();
    (size > HELD_PART).then_some(run.first)
  });
  if let Some(next) = next {
    held.cut(next);
  }
  let runs = held
    .runs()
    .iter()
    .map(|run| {
      let indices = Value::Bytes(bitmap(&run.indices));
      Value::Array(vec![run.first.into(), run.count.into(), indices])
    })
    .collect();
  let map = MapBuilder::new()
    .value("runs", Value::Array(runs))
    .opt("next", held.next().map(Value::from));
  Ok(canonical_bytes(map.build())?)
}

/// Decodes the answer to [`Request::Held`] for the groups from `from` on.
pub fn decode_held(bytes: &[u8], from: u32) -> Result<HeldShards, NetError> {
  let bad = || NetError::Protocol("a list of held shards is malformed".into());
  let mut fields = Fields::new(decode_canonical(bytes)?)?;
  let next = match fields.uint_opt("next")? {
    Some(next) => Some(u32::try_from(next).map_err(|_| bad())?),
    None => None,
  };
  let runs = fields
    .array("runs")?
    .into_iter()
    .map(|run| {
      let [first, count, indices] =
        <[Value; 3]>::try_from(as_array(run, "run")?).map_err(|_| bad())?;
      Ok(HeldRun {
        first: u32::try_from(as_uint(first, "group")?).map_err(|_| bad())?,
        count: u32::try_from(as_uint(count, "count")?).map_err(|_| bad())?,
        indices: set_bits(&as_bytes(indices, "indices")?).ok_or_else(bad)?,
      })
    })
    .collect::<Result<Vec<_>, NetError>>()?;
  closed(fields)?;
  let forward = next.is_none_or(|next| next > from);
  let starts = runs.first().is_none_or(|run| run.first >= from);
  HeldShards::from_runs(runs, next)
    .filter(|_| forward && starts)
    .ok_or_else(bad)
}

/// A bitmap of ascending `indices`: index `i` is bit `i % 8`, counted from
/// the lowest, of byte `i / 8`, and the last byte is not 0.
fn bitmap(indices: &[u16]) -> Vec<u8> {
  let len = indices.last().map_or(0, |last| usize::from(last / 8) + 1);
  let mut bits = vec![0; len];
  for index in indices {
    bits[usize::from(index / 8)] |= 1 << (index % 8);
  }
  bits
}

fn set_bits(bits: &[u8]) -> Option<Vec<u16>> {
  if bits.last() == Some(&0) || bits.len() > usize::from(u16::MAX / 8) + 1 {
    return None;
  }
  let set = (0..bits.len() * 8).filter(|i| bits[i / 8] >> (i % 8) & 1 == 1);
  Some(set.map(|i| i as u16).collect())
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

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_long_list_of_held_shards_comes_in_parts() -> Result<(), NetError> {
    // One shard of each group, never the same as in the group before.
    let shards = || (0..200_000u32).map(|group| (group, (group % 40) as u16));
    let whole = HeldShards::from_sorted(shards());
    let mut read = HeldShards::default();
    let (mut from, mut parts) = (0, 0);
    loop {
      let rest = HeldShards::from_sorted(shards().filter(|(group, _)| *group >= from));
      let bytes = encode_held(rest)?;
      assert!(bytes.len() <= MAX_HELD);
      let part = decode_held(&bytes, from)?;
      let next = part.next();
      read.append(part);
      parts += 1;
      match next {
        Some(next) => from = next,
        None => break,
      }
    }
    assert!(parts > 1, "{parts} parts");
    assert_eq!(read, whole);
    Ok(())
  }

  #[test]
  fn a_part_that_does_not_go_on_is_refused() -> Result<(), NetError> {
    let mut held = HeldShards::from_sorted([(7, 1)]);
    held.cut(9);
    let bytes = encode_held(held)?;
    assert!(decode_held(&bytes, 5).is_ok());
    assert!(
      decode_held(&bytes, 9).is_err(),
      "it would be asked for forever"
    );
    assert!(
      decode_held(&bytes, 8).is_err(),
      "it starts before the group"
    );
    Ok(())
  }
}
