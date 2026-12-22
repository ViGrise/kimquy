//! Regenerating any range of a compressed stored stream from the original
//! file, so a node that keeps a whole file serves its shards without keeping
//! the compressed stream as well.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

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

  fn frame_start(&self, number: usize) -> u64 {
    number
      .checked_sub(1)
      .and_then(|before| self.frame_ends.get(before))
      .copied()
      .unwrap_or(0)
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
      .as_chunks::<8>()
      .0
      .iter()
      .map(|c| u64::from_le_bytes(*c))
      .collect();
    Some(Self {
      frame_ends,
      seek_table: bytes[4 + ends_len..].to_vec(),
    })
  }
}

/// Returns bytes `range` of the stored stream of `original`, without the
/// stored stream on disk. For a compressed stream, `frames` must be the
/// stream's [`FrameTable`], and `compressed` returns the frames with the
/// numbers it is given, as [`compress_stored_frame`] makes them.
pub fn read_stored_range(
  original: &Path,
  codec: &Codec,
  frames: Option<&FrameTable>,
  range: Range<u64>,
  compressed: impl FnOnce(Range<usize>) -> Result<Vec<Arc<Vec<u8>>>, ContentError>,
) -> Result<Vec<u8>, ContentError> {
  let length = (range.end - range.start) as usize;
  if !matches!(codec, Codec::ZstdSeekable { .. }) {
    let mut file = File::open(original)?;
    let mut out = vec![0u8; length];
    file.seek(SeekFrom::Start(range.start))?;
    file.read_exact(&mut out)?;
    return Ok(out);
  }
  let table = frames.ok_or_else(no_table)?;
  let mut out = Vec::with_capacity(length);
  let first = table.frame_ends.partition_point(|&end| end <= range.start);
  let last = table
    .frame_ends
    .partition_point(|&end| end < range.end)
    .saturating_add(1)
    .min(table.frame_ends.len());
  if first < last {
    for (number, frame) in (first..last).zip(compressed(first..last)?) {
      let start = table.frame_start(number);
      let from = range.start.max(start) - start;
      let to = range.end.min(start + frame.len() as u64) - start;
      out.extend_from_slice(&frame[from as usize..to as usize]);
    }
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

/// Compresses frame `number` of the stored stream of `original` again, with
/// the encoder settings `codec` names.
pub fn compress_stored_frame(
  original: &Path,
  codec: &Codec,
  frames: Option<&FrameTable>,
  number: usize,
) -> Result<Vec<u8>, ContentError> {
  let Codec::ZstdSeekable {
    level, frame_size, ..
  } = codec
  else {
    return Err(ContentError::Zstd("the stream is not compressed".into()));
  };
  let table = frames.ok_or_else(no_table)?;
  let mut file = File::open(original)?;
  let mut raw = vec![0u8; *frame_size as usize];
  file.seek(SeekFrom::Start(number as u64 * u64::from(*frame_size)))?;
  let n = read_up_to(&mut file, &mut raw)?;
  let frame = compress_frame(*level, &raw[..n])?;
  let end = table.frame_ends.get(number).copied().unwrap_or_default();
  if table.frame_start(number) + frame.len() as u64 != end {
    return Err(ContentError::Zstd(format!(
      "frame {number} compresses to a different length"
    )));
  }
  Ok(frame)
}

fn no_table() -> ContentError {
  ContentError::Zstd("a frame table is needed".into())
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
  use crate::{CodecChoice, CompressionOptions, FRAME_SIZE, prepare_stored_stream};
  use std::error::Error;
  use std::fs;

  #[test]
  fn regenerated_ranges_match_the_published_stream_byte_for_byte() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let mut text = Vec::new();
    for i in 0..(3 * FRAME_SIZE / 40) {
      text.extend_from_slice(format!("line {i:08} of the Kim Quy archive\n").as_bytes());
    }
    for len in [text.len(), 2 * FRAME_SIZE] {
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
        let regenerated = read_stored_range(
          &original,
          &stream.codec,
          Some(&table),
          range.clone(),
          |numbers| {
            numbers
              .map(|n| {
                compress_stored_frame(&original, &stream.codec, Some(&table), n).map(Arc::new)
              })
              .collect()
          },
        )?;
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
