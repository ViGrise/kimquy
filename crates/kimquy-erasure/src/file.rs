//! Encoding a whole file into shards and decoding it back.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use kimquy_content::{
  CompressionOptions, ContentId, OriginalWriter, StoredStream, group_ranges, prepare_stored_stream,
};

use crate::group::{GroupDecoder, GroupEncoder};
use crate::{CodingParams, ErasureError, LayoutRecord};

/// Identifies one shard: shard `index` of group `group` of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ShardId {
  /// The file.
  pub content_id: ContentId,
  /// Group number within the stored stream.
  pub group: u32,
  /// Shard index within the group; data shards come first.
  pub index: u16,
}

/// Where encoding puts shards.
pub trait ShardSink {
  /// Keeps one shard.
  fn put(&mut self, id: ShardId, shard: &[u8]) -> io::Result<()>;
}

/// Where decoding gets shards. A source may hold any subset of them.
pub trait ShardSource {
  /// Returns the shard, or `None` if this source does not have it.
  fn get(&mut self, id: ShardId) -> io::Result<Option<Vec<u8>>>;
}

/// Publisher parameters that decide how a file is stored.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EncodeOptions {
  /// Data and parity shard counts.
  pub coding: CodingParams,
  /// Compression of the stored stream.
  pub compression: CompressionOptions,
}

/// The result of encoding a file.
#[derive(Debug, Clone, PartialEq)]
pub struct EncodedFile {
  /// The layout record to publish with the catalog record.
  pub layout: LayoutRecord,
  /// The stored stream. When it is compressed it is the file at the
  /// `compressed_path` given to [`encode_file`], which the caller keeps or removes.
  pub stored: StoredStream,
}

/// Hashes and, when worthwhile, compresses `original`, then encodes every
/// group of the stored stream and hands each shard to `sink`.
pub fn encode_file(
  original: &Path,
  compressed_path: &Path,
  options: &EncodeOptions,
  sink: &mut impl ShardSink,
) -> Result<EncodedFile, ErasureError> {
  let stored = prepare_stored_stream(original, compressed_path, &options.compression)?;
  let params = options.coding;
  let mut input = File::open(&stored.path)?;
  let mut shard_hashes = Vec::new();
  let mut group_bytes = Vec::new();
  let mut encoder = GroupEncoder::new(params);
  for (group, range) in group_ranges(stored.len, params.data()).enumerate() {
    group_bytes.resize((range.end - range.start) as usize, 0);
    input.seek(SeekFrom::Start(range.start))?;
    input.read_exact(&mut group_bytes)?;
    encoder.encode(&group_bytes, |index, shard| {
      shard_hashes.push(*blake3::hash(shard).as_bytes());
      sink.put(shard_id(stored.content_id, group, index)?, shard)?;
      Ok(())
    })?;
  }
  let layout = LayoutRecord::new(
    stored.content_id,
    stored.original_len,
    stored.codec.clone(),
    stored.len,
    params,
    shard_hashes,
  )?;
  Ok(EncodedFile { layout, stored })
}

/// Rebuilds the original file described by `layout` from `source` into `out`.
///
/// Every shard is checked against the layout before use, and a shard that
/// fails the check counts as missing. Data shards are tried first, so a
/// complete set needs no decoding. The decoded file is checked against the
/// ContentID; a mismatch means the layout does not describe this file.
pub fn decode_file(
  layout: &LayoutRecord,
  source: &mut impl ShardSource,
  out: impl Write,
) -> Result<(), ErasureError> {
  let mut writer = OriginalWriter::new(layout.codec(), out)?;
  let mut decoder = GroupDecoder::new(layout.params());
  for group in 0..layout.group_count() {
    let group_len = layout.group_len(group).unwrap_or_default();
    let shards = collect_shards(layout, group, source)?;
    decoder.decode(&shards, group_len, &mut writer)?;
  }
  let decoded = writer.finish()?;
  if decoded.content_id != layout.content_id() || decoded.len != layout.original_len() {
    return Err(ErasureError::ContentMismatch {
      expected: layout.content_id(),
      actual: decoded.content_id,
    });
  }
  Ok(())
}

/// Fetches verified shards of one group until there are enough to rebuild it.
fn collect_shards(
  layout: &LayoutRecord,
  group: usize,
  source: &mut impl ShardSource,
) -> Result<Vec<Option<Vec<u8>>>, ErasureError> {
  let params = layout.params();
  let mut shards = vec![None; params.total()];
  let mut present = 0;
  for (index, slot) in shards.iter_mut().enumerate() {
    if params.is_recoverable(present) {
      break;
    }
    let Some(shard) = source.get(shard_id(layout.content_id(), group, index)?)? else {
      continue;
    };
    if layout.shard_hash(group, index) == Some(blake3::hash(&shard).as_bytes()) {
      *slot = Some(shard);
      present += 1;
    }
  }
  if !params.is_recoverable(present) {
    return Err(ErasureError::NotEnoughShards {
      present,
      needed: params.data(),
    });
  }
  Ok(shards)
}

fn shard_id(content_id: ContentId, group: usize, index: usize) -> Result<ShardId, ErasureError> {
  let group = u32::try_from(group).map_err(|_| ErasureError::Layout("too many groups".into()))?;
  let index = u16::try_from(index).map_err(|_| ErasureError::Layout("too many shards".into()))?;
  Ok(ShardId {
    content_id,
    group,
    index,
  })
}
