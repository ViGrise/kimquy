//! The layout record: how a file is stored and the hash of every shard.
//!
//! It is deterministic CBOR ([`kimquy_content::cbor`]), so a layout always
//! encodes to the same bytes and `LayoutID = BLAKE3(bytes)`. Keys starting
//! with `x-` are extensions: decoding keeps them and encoding writes them back.

use std::fmt;
use std::ops::Range;

use ciborium::Value;
use kimquy_content::cbor::{Fields, MapBuilder, canonical_bytes, decode_canonical};
use kimquy_content::{BlockSize, Codec, ContentId, HASH_LEN, group_count, group_range, write_hex};

use crate::{CodingParams, ErasureError, auto_block_size, shard_size};

/// Version of the layout record format. Bump it with every change to the format.
pub const LAYOUT_FORMAT: u64 = 1;

/// Bytes the data shards of a full group may take together.
pub const MAX_GROUP: u64 = 1 << 30;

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

/// The sizes a layout record gives: how many groups a file has and how long
/// they and their shards are. It takes a few bytes however long the file is,
/// where the record holds a hash for every shard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutShape {
  /// Length of the original file.
  pub original_len: u64,
  /// Length of the stored stream.
  pub stored_len: u64,
  /// Coding parameters of every group.
  pub params: CodingParams,
  /// Bytes of a full shard.
  pub block_size: BlockSize,
}

impl LayoutShape {
  /// Bytes of a full group of the stored stream.
  pub fn group_size(&self) -> u64 {
    self.block_size.group_size(self.params.data())
  }

  /// Number of groups.
  pub fn group_count(&self) -> usize {
    group_count(self.stored_len, self.group_size()) as usize
  }

  /// Length of group `group` of the stored stream.
  pub fn group_len(&self, group: usize) -> Option<u64> {
    self.group_range(group).map(|r| r.end - r.start)
  }

  /// Where group `group` lies in the stored stream.
  pub fn group_range(&self, group: usize) -> Option<Range<u64>> {
    group_range(self.stored_len, self.group_size(), group as u64)
  }

  /// Length of each shard of group `group`.
  pub fn shard_len(&self, group: usize) -> Option<u64> {
    Some(shard_size(self.group_len(group)?, self.params) as u64)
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
  block_size: BlockSize,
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
    block_size: BlockSize,
    shard_hashes: Vec<[u8; HASH_LEN]>,
  ) -> Result<Self, ErasureError> {
    let layout = Self {
      content_id,
      original_len,
      codec,
      stored_len,
      params,
      block_size,
      shard_hashes,
      extensions: Vec::new(),
    };
    // A node holds a whole group in memory to encode or rebuild it.
    if block_size.group_size(params.data()) > MAX_GROUP {
      return Err(ErasureError::Layout(format!(
        "a group of {} data shards of {} bytes is larger than {MAX_GROUP} bytes",
        params.data(),
        block_size.bytes()
      )));
    }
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

  /// Bytes of a full shard.
  pub fn block_size(&self) -> BlockSize {
    self.block_size
  }

  /// Bytes of a piece of the file's torrent. Of a file stored as it is,
  /// every data shard of a full group is a piece; a compressed file, whose
  /// shards are no part of the original, takes the pieces its original would.
  pub fn piece_size(&self) -> BlockSize {
    match self.codec {
      Codec::None => self.block_size,
      Codec::ZstdSeekable { .. } => auto_block_size(&Codec::None, self.original_len, self.params),
    }
  }

  /// Coding parameters of every group.
  pub fn params(&self) -> CodingParams {
    self.params
  }

  /// Its sizes, without the shard hashes.
  pub fn shape(&self) -> LayoutShape {
    LayoutShape {
      original_len: self.original_len,
      stored_len: self.stored_len,
      params: self.params,
      block_size: self.block_size,
    }
  }

  /// Number of groups.
  pub fn group_count(&self) -> usize {
    self.shape().group_count()
  }

  /// Length of group `group` of the stored stream.
  pub fn group_len(&self, group: usize) -> Option<u64> {
    self.shape().group_len(group)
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
      Codec::None => MapBuilder::new().text("name", "none"),
      Codec::ZstdSeekable {
        library_version,
        level,
        frame_size,
      } => MapBuilder::new()
        .text("name", "zstd-seekable")
        .text("library_version", library_version)
        .int("level", i64::from(*level))
        .uint("frame_size", u64::from(*frame_size)),
    };
    let map = MapBuilder::new()
      .uint("format", LAYOUT_FORMAT)
      .bytes("content_id", &self.content_id.0)
      .uint("original_len", self.original_len)
      .value("codec", codec.build())
      .uint("stored_len", self.stored_len)
      .uint("block_size", self.block_size.bytes() as u64)
      .uint("data", self.params.data() as u64)
      .uint("parity", self.params.parity() as u64)
      .bytes("shard_hashes", &self.shard_hashes.concat())
      .extensions(&self.extensions);
    Ok(canonical_bytes(map.build())?)
  }

  /// The layout's identifier.
  pub fn id(&self) -> Result<LayoutId, ErasureError> {
    Ok(LayoutId(*blake3::hash(&self.encode()?).as_bytes()))
  }

  /// Decodes a layout record and checks that it is consistent.
  pub fn decode(bytes: &[u8]) -> Result<Self, ErasureError> {
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    let format = fields.uint("format")?;
    if format != LAYOUT_FORMAT {
      return Err(ErasureError::Layout(format!(
        "unsupported layout format {format}"
      )));
    }
    let block_size = BlockSize::new(fields.uint("block_size")?).ok_or_else(|| {
      ErasureError::Layout("the block size is not a power of two from 1 to 16 MiB".into())
    })?;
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
        level: i32::try_from(codec_fields.int("level")?)
          .map_err(|e| ErasureError::Layout(e.to_string()))?,
        frame_size: u32::try_from(codec_fields.uint("frame_size")?)
          .map_err(|e| ErasureError::Layout(e.to_string()))?,
      },
      other => return Err(ErasureError::Layout(format!("unknown codec {other}"))),
    };
    // The codec decides how shards are rebuilt, so it takes no extension keys.
    if !codec_fields.finish()?.is_empty() {
      return Err(ErasureError::Layout(
        "the codec takes no extension keys".into(),
      ));
    }
    let hashes = fields.bytes("shard_hashes")?;
    if hashes.len() % HASH_LEN != 0 {
      return Err(ErasureError::Layout(
        "shard hashes are not whole hashes".into(),
      ));
    }
    let shard_hashes = hashes.as_chunks::<HASH_LEN>().0.to_vec();
    let mut layout = Self::new(
      content_id,
      original_len,
      codec,
      stored_len,
      params,
      block_size,
      shard_hashes,
    )?;
    layout.extensions = fields.finish()?;
    Ok(layout)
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
      BlockSize::MIN,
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

    let mut codec_extended = entries.clone();
    for (key, value) in &mut codec_extended {
      if key == &Value::Text("codec".into())
        && let Value::Map(codec) = value
      {
        codec.push((Value::Text("x-note".into()), Value::Bool(true)));
      }
    }
    assert!(
      LayoutRecord::decode(&canonical_bytes(Value::Map(codec_extended))?).is_err(),
      "the codec map is closed"
    );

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
      BlockSize::MIN,
      vec![[0; HASH_LEN]],
    );
    assert!(matches!(result, Err(ErasureError::Layout(_))));
    Ok(())
  }
}
