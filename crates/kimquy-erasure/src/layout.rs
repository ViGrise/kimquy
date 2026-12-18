//! The layout record: how a file is stored and the hash of every shard.
//!
//! It is CBOR in the core deterministic encoding of RFC 8949 (shortest
//! integers, definite lengths, map keys sorted by their encoded bytes), so a
//! layout always encodes to the same bytes and `LayoutID = BLAKE3(bytes)`.
//! Keys starting with `x-` are extensions: decoding keeps them and encoding
//! writes them back.

use std::fmt;

use ciborium::Value;
use ciborium::value::Integer;
use kimquy_content::{BLOCK_SIZE, Codec, ContentId, HASH_LEN, group_ranges, write_hex};

use crate::{CodingParams, ErasureError};

/// Version of the layout record format. Bump only with a decision-log entry.
pub const LAYOUT_FORMAT: u64 = 1;

/// Identifier of a layout record: the BLAKE3 hash of its encoding.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LayoutId(pub [u8; HASH_LEN]);

impl fmt::Display for LayoutId {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write_hex(f, &self.0)
  }
}

impl fmt::Debug for LayoutId {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "LayoutId(")?;
    write_hex(f, &self.0)?;
    write!(f, ")")
  }
}

/// How one file is stored: its codec, coding parameters and shard hashes.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutRecord {
  content_id: ContentId,
  original_len: u64,
  codec: Codec,
  stored_len: u64,
  params: CodingParams,
  shard_hashes: Vec<[u8; HASH_LEN]>,
  extensions: Vec<(String, Value)>,
}

impl LayoutRecord {
  /// Builds a layout. `shard_hashes` lists every shard of every group, group
  /// by group, and must match the group count of `stored_len`.
  pub fn new(
    content_id: ContentId,
    original_len: u64,
    codec: Codec,
    stored_len: u64,
    params: CodingParams,
    shard_hashes: Vec<[u8; HASH_LEN]>,
  ) -> Result<Self, ErasureError> {
    let layout = Self {
      content_id,
      original_len,
      codec,
      stored_len,
      params,
      shard_hashes,
      extensions: Vec::new(),
    };
    let expected = layout.group_count() * params.total();
    if layout.shard_hashes.len() != expected {
      return Err(ErasureError::Layout(format!(
        "{} shard hashes for {expected} shards",
        layout.shard_hashes.len()
      )));
    }
    Ok(layout)
  }

  /// Hash of the original file.
  pub fn content_id(&self) -> ContentId {
    self.content_id
  }

  /// Length of the original file.
  pub fn original_len(&self) -> u64 {
    self.original_len
  }

  /// Codec of the stored stream.
  pub fn codec(&self) -> &Codec {
    &self.codec
  }

  /// Length of the stored stream.
  pub fn stored_len(&self) -> u64 {
    self.stored_len
  }

  /// Coding parameters of every group.
  pub fn params(&self) -> CodingParams {
    self.params
  }

  /// Number of groups.
  pub fn group_count(&self) -> usize {
    group_ranges(self.stored_len, self.params.data()).count()
  }

  /// Length of group `group` of the stored stream.
  pub fn group_len(&self, group: usize) -> Option<u64> {
    group_ranges(self.stored_len, self.params.data())
      .nth(group)
      .map(|r| r.end - r.start)
  }

  /// BLAKE3 hash of shard `index` of group `group`.
  pub fn shard_hash(&self, group: usize, index: usize) -> Option<&[u8; HASH_LEN]> {
    if index >= self.params.total() {
      return None;
    }
    self.shard_hashes.get(group * self.params.total() + index)
  }

  /// Encodes the layout in the deterministic form its ID is computed from.
  pub fn encode(&self) -> Result<Vec<u8>, ErasureError> {
    let codec = match &self.codec {
      Codec::None => vec![text_entry("name", "none")],
      Codec::ZstdSeekable {
        library_version,
        level,
        frame_size,
      } => vec![
        text_entry("name", "zstd-seekable"),
        text_entry("library_version", library_version),
        (
          Value::Text("level".into()),
          Value::Integer(Integer::from(*level)),
        ),
        uint_entry("frame_size", u64::from(*frame_size)),
      ],
    };
    let mut entries = vec![
      uint_entry("format", LAYOUT_FORMAT),
      (
        Value::Text("content_id".into()),
        Value::Bytes(self.content_id.0.to_vec()),
      ),
      uint_entry("original_len", self.original_len),
      (Value::Text("codec".into()), Value::Map(codec)),
      uint_entry("stored_len", self.stored_len),
      uint_entry("block_size", BLOCK_SIZE as u64),
      uint_entry("data", self.params.data() as u64),
      uint_entry("parity", self.params.parity() as u64),
      (
        Value::Text("shard_hashes".into()),
        Value::Bytes(self.shard_hashes.concat()),
      ),
    ];
    entries.extend(
      self
        .extensions
        .iter()
        .map(|(k, v)| (Value::Text(k.clone()), v.clone())),
    );
    canonical_bytes(Value::Map(entries))
  }

  /// The layout's identifier.
  pub fn id(&self) -> Result<LayoutId, ErasureError> {
    Ok(LayoutId(*blake3::hash(&self.encode()?).as_bytes()))
  }

  /// Decodes a layout record and checks that it is consistent.
  pub fn decode(bytes: &[u8]) -> Result<Self, ErasureError> {
    let value: Value =
      ciborium::from_reader(bytes).map_err(|e| ErasureError::Layout(e.to_string()))?;
    let mut fields = Fields::new(value)?;
    let format = fields.uint("format")?;
    if format != LAYOUT_FORMAT {
      return Err(ErasureError::Layout(format!(
        "unsupported layout format {format}"
      )));
    }
    if fields.uint("block_size")? != BLOCK_SIZE as u64 {
      return Err(ErasureError::Layout(
        "block size differs from this format version".into(),
      ));
    }
    let content_id = ContentId(fields.hash("content_id")?);
    let original_len = fields.uint("original_len")?;
    let stored_len = fields.uint("stored_len")?;
    let params = CodingParams::new(
      usize::try_from(fields.uint("data")?).map_err(|e| ErasureError::Layout(e.to_string()))?,
      usize::try_from(fields.uint("parity")?).map_err(|e| ErasureError::Layout(e.to_string()))?,
    )?;
    let mut codec_fields = Fields::new(fields.take("codec")?)?;
    let codec = match codec_fields.text("name")?.as_str() {
      "none" => Codec::None,
      "zstd-seekable" => Codec::ZstdSeekable {
        library_version: codec_fields.text("library_version")?,
        level: codec_fields.int("level")?,
        frame_size: u32::try_from(codec_fields.uint("frame_size")?)
          .map_err(|e| ErasureError::Layout(e.to_string()))?,
      },
      other => return Err(ErasureError::Layout(format!("unknown codec {other}"))),
    };
    codec_fields.finish()?;
    let hashes = fields.bytes("shard_hashes")?;
    if hashes.len() % HASH_LEN != 0 {
      return Err(ErasureError::Layout(
        "shard hashes are not whole hashes".into(),
      ));
    }
    let shard_hashes = hashes
      .chunks_exact(HASH_LEN)
      .map(|c| c.try_into().unwrap_or([0; HASH_LEN]))
      .collect();
    let mut layout = Self::new(
      content_id,
      original_len,
      codec,
      stored_len,
      params,
      shard_hashes,
    )?;
    layout.extensions = fields.finish()?;
    Ok(layout)
  }
}

fn text_entry(key: &str, value: &str) -> (Value, Value) {
  (Value::Text(key.into()), Value::Text(value.into()))
}

fn uint_entry(key: &str, value: u64) -> (Value, Value) {
  (
    Value::Text(key.into()),
    Value::Integer(Integer::from(value)),
  )
}

/// Encodes `value` with every map's keys sorted by their encoded bytes.
pub(crate) fn canonical_bytes(value: Value) -> Result<Vec<u8>, ErasureError> {
  let mut out = Vec::new();
  ciborium::into_writer(&sort_maps(value)?, &mut out)
    .map_err(|e| ErasureError::Layout(e.to_string()))?;
  Ok(out)
}

fn sort_maps(value: Value) -> Result<Value, ErasureError> {
  Ok(match value {
    Value::Map(entries) => {
      let mut keyed = Vec::with_capacity(entries.len());
      for (k, v) in entries {
        let mut key_bytes = Vec::new();
        ciborium::into_writer(&k, &mut key_bytes)
          .map_err(|e| ErasureError::Layout(e.to_string()))?;
        keyed.push((key_bytes, k, sort_maps(v)?));
      }
      keyed.sort_by(|a, b| a.0.cmp(&b.0));
      if keyed.windows(2).any(|w| w[0].0 == w[1].0) {
        return Err(ErasureError::Layout("duplicate map key".into()));
      }
      Value::Map(keyed.into_iter().map(|(_, k, v)| (k, v)).collect())
    }
    Value::Array(items) => {
      Value::Array(items.into_iter().map(sort_maps).collect::<Result<_, _>>()?)
    }
    other => other,
  })
}

/// The entries of a decoded map, taken one by one.
struct Fields(Vec<(String, Value)>);

impl Fields {
  fn new(value: Value) -> Result<Self, ErasureError> {
    let Value::Map(entries) = value else {
      return Err(ErasureError::Layout("expected a map".into()));
    };
    let mut fields = Vec::with_capacity(entries.len());
    for (k, v) in entries {
      let Value::Text(k) = k else {
        return Err(ErasureError::Layout("map keys must be text".into()));
      };
      fields.push((k, v));
    }
    Ok(Self(fields))
  }

  fn take(&mut self, key: &str) -> Result<Value, ErasureError> {
    let pos = self
      .0
      .iter()
      .position(|(k, _)| k == key)
      .ok_or_else(|| ErasureError::Layout(format!("missing field {key}")))?;
    Ok(self.0.remove(pos).1)
  }

  fn uint(&mut self, key: &str) -> Result<u64, ErasureError> {
    match self.take(key)? {
      Value::Integer(i) => u64::try_from(i).map_err(|e| ErasureError::Layout(e.to_string())),
      _ => Err(ErasureError::Layout(format!(
        "{key} must be an unsigned integer"
      ))),
    }
  }

  fn int(&mut self, key: &str) -> Result<i32, ErasureError> {
    match self.take(key)? {
      Value::Integer(i) => i32::try_from(i).map_err(|e| ErasureError::Layout(e.to_string())),
      _ => Err(ErasureError::Layout(format!("{key} must be an integer"))),
    }
  }

  fn text(&mut self, key: &str) -> Result<String, ErasureError> {
    match self.take(key)? {
      Value::Text(t) => Ok(t),
      _ => Err(ErasureError::Layout(format!("{key} must be text"))),
    }
  }

  fn bytes(&mut self, key: &str) -> Result<Vec<u8>, ErasureError> {
    match self.take(key)? {
      Value::Bytes(b) => Ok(b),
      _ => Err(ErasureError::Layout(format!("{key} must be bytes"))),
    }
  }

  fn hash(&mut self, key: &str) -> Result<[u8; HASH_LEN], ErasureError> {
    self
      .bytes(key)?
      .try_into()
      .map_err(|_| ErasureError::Layout(format!("{key} must be a hash")))
  }

  /// Returns the remaining `x-` extension entries; any other leftover key is an error.
  fn finish(self) -> Result<Vec<(String, Value)>, ErasureError> {
    if let Some((k, _)) = self.0.iter().find(|(k, _)| !k.starts_with("x-")) {
      return Err(ErasureError::Layout(format!("unknown field {k}")));
    }
    Ok(self.0)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::error::Error;

  fn sample(codec: Codec) -> Result<LayoutRecord, ErasureError> {
    let params = CodingParams::new(2, 2)?;
    let hashes = (0..8u8).map(|i| [i; HASH_LEN]).collect();
    LayoutRecord::new(
      ContentId([7; HASH_LEN]),
      3_000_000,
      codec,
      3_000_000,
      params,
      hashes,
    )
  }

  #[test]
  fn decoding_returns_the_same_layout_and_id() -> Result<(), Box<dyn Error>> {
    let zstd = Codec::ZstdSeekable {
      library_version: "1.6.0".into(),
      level: 19,
      frame_size: 1 << 20,
    };
    for codec in [Codec::None, zstd] {
      let layout = sample(codec)?;
      let decoded = LayoutRecord::decode(&layout.encode()?)?;
      assert_eq!(decoded, layout);
      assert_eq!(decoded.id()?, layout.id()?);
    }
    Ok(())
  }

  #[test]
  fn keeps_extensions_and_rejects_unknown_fields() -> Result<(), Box<dyn Error>> {
    let layout = sample(Codec::None)?;
    let Value::Map(mut entries) = ciborium::from_reader::<Value, _>(&layout.encode()?[..])? else {
      return Err("layout is not a map".into());
    };
    entries.push((Value::Text("x-note".into()), Value::Text("kept".into())));
    let extended = canonical_bytes(Value::Map(entries.clone()))?;
    assert_eq!(LayoutRecord::decode(&extended)?.encode()?, extended);

    entries.push((Value::Text("surprise".into()), Value::Bool(true)));
    let unknown = canonical_bytes(Value::Map(entries))?;
    assert!(matches!(
      LayoutRecord::decode(&unknown),
      Err(ErasureError::Layout(_))
    ));
    Ok(())
  }

  #[test]
  fn rejects_a_shard_hash_count_that_does_not_match_the_groups() -> Result<(), Box<dyn Error>> {
    let params = CodingParams::new(2, 2)?;
    let result = LayoutRecord::new(
      ContentId([0; HASH_LEN]),
      10,
      Codec::None,
      10,
      params,
      vec![[0; HASH_LEN]],
    );
    assert!(matches!(result, Err(ErasureError::Layout(_))));
    Ok(())
  }
}
