//! Regenerating any range of a compressed stored stream from the original
//! file, so a node that keeps a whole file serves its shards without keeping
//! the compressed stream as well.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

use zeekstd::SeekTable;

use crate::compression::encode_options;
use crate::{Codec, ContentError};

/// Where each frame of a compressed stored stream ends, and the seek table
/// that follows the frames. Small enough to cache: 8 bytes per MiB of file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameTable {
  frame_ends: Vec<u64>,
  seek_table: Vec<u8>,
}

impl FrameTable {
  /// Reads the frame boundaries and seek table of a compressed stored stream.
  pub fn from_stored_stream(stored: &Path) -> Result<Self, ContentError> {
    let mut file = File::open(stored)?;
    let table = SeekTable::from_seekable(&mut file).map_err(zstd_error)?;
    let frame_ends = (0..table.num_frames())
      .map(|i| table.frame_end_comp(i).map_err(zstd_error))
      .collect::<Result<Vec<_>, _>>()?;
    let frames_len = table.size_comp();
    let mut seek_table = Vec::new();
    file.seek(SeekFrom::Start(frames_len))?;
    file.read_to_end(&mut seek_table)?;
    Ok(Self {
      frame_ends,
      seek_table,
    })
  }

  /// Length of the stored stream.
  pub fn stored_len(&self) -> u64 {
    self.frames_len() + self.seek_table.len() as u64
  }

  fn frames_len(&self) -> u64 {
    self.frame_ends.last().copied().unwrap_or(0)
  }

  /// Serializes the table for a cache.
  pub fn to_bytes(&self) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + 8 * self.frame_ends.len() + self.seek_table.len());
    out.extend_from_slice(&(self.frame_ends.len() as u32).to_le_bytes());
    for end in &self.frame_ends {
      out.extend_from_slice(&end.to_le_bytes());
    }
    out.extend_from_slice(&self.seek_table);
    out
  }

  /// Reads a table written by [`FrameTable::to_bytes`].
  pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
    let count = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
    let ends_len = count.checked_mul(8)?;
    let ends = bytes.get(4..4 + ends_len)?;
    let frame_ends = ends
      .chunks_exact(8)
      .map(|c| c.try_into().map(u64::from_le_bytes))
      .collect::<Result<_, _>>()
      .ok()?;
    Some(Self {
      frame_ends,
      seek_table: bytes[4 + ends_len..].to_vec(),
    })
  }
}

/// Returns bytes `range` of the stored stream of `original`, without the
/// stored stream on disk. For a compressed stream it compresses the frames
/// that overlap the range again with the encoder settings the codec names;
/// `frames` must then be the stream's [`FrameTable`].
pub fn read_stored_range(
  original: &Path,
  codec: &Codec,
  frames: Option<&FrameTable>,
  range: Range<u64>,
) -> Result<Vec<u8>, ContentError> {
  let mut file = File::open(original)?;
  let Codec::ZstdSeekable {
    level, frame_size, ..
  } = codec
  else {
    let mut out = vec![0u8; (range.end - range.start) as usize];
    file.seek(SeekFrom::Start(range.start))?;
    file.read_exact(&mut out)?;
    return Ok(out);
  };
  let table = frames.ok_or_else(|| ContentError::Zstd("a frame table is needed".into()))?;
  let mut out = Vec::with_capacity((range.end - range.start) as usize);
  let first = table.frame_ends.partition_point(|&end| end <= range.start);
  let mut raw = vec![0u8; *frame_size as usize];
  for (i, &end) in table.frame_ends.iter().enumerate().skip(first) {
    let start = if i == 0 { 0 } else { table.frame_ends[i - 1] };
    if start >= range.end {
      break;
    }
    file.seek(SeekFrom::Start(i as u64 * u64::from(*frame_size)))?;
    let n = read_up_to(&mut file, &mut raw)?;
    let frame = compress_frame(*level, &raw[..n])?;
    if frame.len() as u64 != end - start {
      return Err(ContentError::Zstd(format!(
        "frame {i} compresses to a different length"
      )));
    }
    let from = range.start.max(start) - start;
    let to = range.end.min(end) - start;
    out.extend_from_slice(&frame[from as usize..to as usize]);
  }
  let frames_len = table.frames_len();
  if range.end > frames_len {
    let from = range.start.max(frames_len) - frames_len;
    let to = range.end - frames_len;
    let tail = table
      .seek_table
      .get(from as usize..to as usize)
      .ok_or_else(|| ContentError::Zstd("range past the end of the stream".into()))?;
    out.extend_from_slice(tail);
  }
  Ok(out)
}

fn read_up_to(file: &mut File, buf: &mut [u8]) -> std::io::Result<usize> {
  let mut filled = 0;
  while filled < buf.len() {
    let n = file.read(&mut buf[filled..])?;
    if n == 0 {
      break;
    }
    filled += n;
  }
  Ok(filled)
}

fn compress_frame(level: i32, data: &[u8]) -> Result<Vec<u8>, ContentError> {
  let mut encoder = encode_options(level)
    .into_raw_encoder()
    .map_err(zstd_error)?;
  let mut out = Vec::new();
  let mut buf = vec![0u8; 1 << 17];
  let mut pos = 0;
  while pos < data.len() {
    let progress = encoder
      .compress(&data[pos..], &mut buf)
      .map_err(zstd_error)?;
    out.extend_from_slice(&buf[..progress.out_progress()]);
    pos += progress.in_progress();
  }
  loop {
    let progress = encoder.end_frame(&mut buf).map_err(zstd_error)?;
    out.extend_from_slice(&buf[..progress.out_progress()]);
    if progress.data_left() == 0 {
      break;
    }
  }
  Ok(out)
}

fn zstd_error(e: zeekstd::Error) -> ContentError {
  ContentError::Zstd(e.to_string())
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::{BLOCK_SIZE, CodecChoice, CompressionOptions, prepare_stored_stream};
  use std::error::Error;
  use std::fs;

  #[test]
  fn regenerated_ranges_match_the_published_stream_byte_for_byte() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let mut text = Vec::new();
    for i in 0..(3 * BLOCK_SIZE / 40) {
      text.extend_from_slice(format!("line {i:08} of the Kim Quy archive\n").as_bytes());
    }
    for len in [text.len(), 2 * BLOCK_SIZE] {
      let original = dir.path().join(format!("archive-{len}.txt"));
      fs::write(&original, &text[..len])?;
      let options = CompressionOptions {
        choice: CodecChoice::Zstd,
        level: 3,
        ..Default::default()
      };
      let stream =
        prepare_stored_stream(&original, &dir.path().join(format!("{len}.zst")), &options)?;
      let published = fs::read(&stream.path)?;
      let table = FrameTable::from_stored_stream(&stream.path)?;
      assert_eq!(table.stored_len(), published.len() as u64);
      assert_eq!(
        FrameTable::from_bytes(&table.to_bytes()),
        Some(table.clone())
      );

      let end = published.len() as u64;
      for range in [0..end, 0..1, 7..end / 2, end / 3..end - 3, end - 20..end] {
        let regenerated = read_stored_range(&original, &stream.codec, Some(&table), range.clone())?;
        assert_eq!(
          regenerated,
          published[range.start as usize..range.end as usize],
          "{len} {range:?}"
        );
      }
    }
    Ok(())
  }
}
