//! Shared verification: shards rebuilt from an untrusted source count only
//! when each matches the layout record.

use std::fs::{self, File};
use std::io::{self, BufWriter, Read};
use std::path::Path;

use kimquy_content::{Codec, CodecChoice, CompressionOptions, group_ranges};
use kimquy_erasure::{EncodeOptions, LayoutRecord, ShardId, ShardSink, encode_file, encode_group};

use crate::{Source, SourceError};

/// Every shard of group `group` of the file `layout` describes, rebuilt from
/// the original bytes `source` returns for `identifier` and checked against
/// the layout record. An uncompressed file is read for the group's range
/// alone when the source serves ranges; otherwise the whole file is fetched
/// into `scratch`, checked against the ContentID and encoded again with the
/// encoder the layout names. The files written to `scratch` are removed.
pub fn group_shards(
  source: &dyn Source,
  identifier: &str,
  layout: &LayoutRecord,
  group: usize,
  scratch: &Path,
) -> Result<Vec<Vec<u8>>, SourceError> {
  let params = layout.params();
  let range = group_ranges(layout.stored_len(), params.data())
    .nth(group)
    .ok_or_else(|| SourceError::Unavailable(format!("the file has no group {group}")))?;
  let shards = if matches!(layout.codec(), Codec::None) && source.supports_ranges() {
    let mut bytes = Vec::with_capacity((range.end - range.start) as usize);
    source.read(identifier, range.clone(), &mut bytes)?;
    if bytes.len() as u64 != range.end - range.start {
      return Err(SourceError::Mismatch);
    }
    encode_group(&bytes, params).map_err(|e| SourceError::Unavailable(e.to_string()))?
  } else {
    fs::create_dir_all(scratch)?;
    let original = scratch.join(format!("source-{}", layout.content_id()));
    let stored = scratch.join(format!("source-{}.zst", layout.content_id()));
    let result = whole_file_group(source, identifier, layout, group, &original, &stored);
    let _ = fs::remove_file(&original);
    let _ = fs::remove_file(&stored);
    result?
  };
  for (index, shard) in shards.iter().enumerate() {
    if layout.shard_hash(group, index) != Some(blake3::hash(shard).as_bytes()) {
      return Err(SourceError::Mismatch);
    }
  }
  Ok(shards)
}

fn whole_file_group(
  source: &dyn Source,
  identifier: &str,
  layout: &LayoutRecord,
  group: usize,
  original: &Path,
  stored: &Path,
) -> Result<Vec<Vec<u8>>, SourceError> {
  let len = layout.original_len();
  {
    let mut out = BufWriter::new(File::create(original)?);
    source.read(identifier, 0..len, &mut out)?;
    io::Write::flush(&mut out)?;
  }
  if fs::metadata(original)?.len() != len || hash_file(original)? != layout.content_id().0 {
    return Err(SourceError::Mismatch);
  }
  let compression = match layout.codec() {
    Codec::None => CompressionOptions {
      choice: CodecChoice::None,
      ..CompressionOptions::default()
    },
    Codec::ZstdSeekable { level, .. } => CompressionOptions {
      choice: CodecChoice::Zstd,
      level: *level,
      ..CompressionOptions::default()
    },
  };
  let options = EncodeOptions {
    coding: layout.params(),
    compression,
  };
  let mut sink = OneGroup {
    group: group as u32,
    shards: Vec::new(),
  };
  encode_file(original, stored, &options, &mut sink)
    .map_err(|e| SourceError::Unavailable(e.to_string()))?;
  Ok(sink.shards)
}

fn hash_file(path: &Path) -> Result<[u8; 32], SourceError> {
  let mut hasher = blake3::Hasher::new();
  let mut file = File::open(path)?;
  let mut buffer = vec![0; 1 << 16];
  loop {
    let n = file.read(&mut buffer)?;
    if n == 0 {
      break;
    }
    hasher.update(&buffer[..n]);
  }
  Ok(*hasher.finalize().as_bytes())
}

/// Keeps the shards of one group.
struct OneGroup {
  group: u32,
  shards: Vec<Vec<u8>>,
}

impl ShardSink for OneGroup {
  fn put(&mut self, id: ShardId, shard: &[u8]) -> io::Result<()> {
    if id.group == self.group {
      self.shards.push(shard.to_vec());
    }
    Ok(())
  }
}
