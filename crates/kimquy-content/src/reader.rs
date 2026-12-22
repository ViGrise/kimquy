//! Reading original bytes at any position of a stored stream.

use std::io::{self, Read, Seek, SeekFrom};

use zeekstd::Decoder;

use crate::{Codec, ContentError};

/// Reads the original file that a stored stream encodes at any position,
/// decoding only the frames a read covers.
pub struct OriginalReader<S> {
  inner: Inner<S>,
  len: u64,
}

enum Inner<S> {
  Plain(S),
  Zstd(Box<Decoder<'static, S>>),
}

impl<S: Read + Seek> OriginalReader<S> {
  /// Reads `stored`, encoded with `codec`, as an original file of `len` bytes.
  pub fn new(codec: &Codec, stored: S, len: u64) -> Result<Self, ContentError> {
    let inner = match codec {
      Codec::None => Inner::Plain(stored),
      Codec::ZstdSeekable { .. } => Inner::Zstd(Box::new(
        Decoder::new(stored).map_err(|e| ContentError::Zstd(e.to_string()))?,
      )),
    };
    Ok(Self { inner, len })
  }

  /// Reads `length` bytes at `offset`; fewer only where the file ends.
  pub fn read_at(&mut self, offset: u64, length: usize) -> io::Result<Vec<u8>> {
    let left = self.len.saturating_sub(offset);
    let mut bytes = vec![0; usize::try_from(left).unwrap_or(usize::MAX).min(length)];
    if bytes.is_empty() {
      return Ok(bytes);
    }
    match &mut self.inner {
      Inner::Plain(stored) => {
        stored.seek(SeekFrom::Start(offset))?;
        stored.read_exact(&mut bytes)?;
      }
      Inner::Zstd(decoder) => {
        let decoded = decode_at(decoder, offset, &mut bytes);
        if decoded.is_err() {
          // A failed read leaves the decoder inside a frame.
          decoder.reset();
        }
        decoded?;
      }
    }
    Ok(bytes)
  }
}

fn decode_at<S: Read + Seek>(
  decoder: &mut Decoder<'static, S>,
  offset: u64,
  bytes: &mut [u8],
) -> io::Result<()> {
  decoder.set_offset(offset).map_err(io::Error::other)?;
  let mut filled = 0;
  while filled < bytes.len() {
    match decoder
      .decompress(&mut bytes[filled..])
      .map_err(io::Error::other)?
    {
      0 => return Err(io::ErrorKind::UnexpectedEof.into()),
      n => filled += n,
    }
  }
  Ok(())
}

#[cfg(test)]
mod tests {
  use std::error::Error;
  use std::fs::{self, File};

  use super::*;
  use crate::{FRAME_SIZE, prepare_stored_stream};

  #[test]
  fn any_range_of_a_compressed_file_reads_as_the_original() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let text: Vec<u8> = (0..400_000)
      .flat_map(|n: u32| format!("{n}\n").into_bytes())
      .collect();
    let original = dir.path().join("numbers.txt");
    fs::write(&original, &text)?;
    let stream = prepare_stored_stream(
      &original,
      &dir.path().join("numbers.zst"),
      &Default::default(),
    )?;
    assert!(matches!(stream.codec, Codec::ZstdSeekable { .. }));
    let mut reader =
      OriginalReader::new(&stream.codec, File::open(&stream.path)?, text.len() as u64)?;
    // Forward within a frame, across frames, backward, and past the end.
    for (offset, length) in [
      (10, 100),
      (5_000, 100),
      (FRAME_SIZE - 50, 100),
      (2 * FRAME_SIZE + 7, 300_000),
      (0, 64),
      (text.len() - 10, 100),
      (text.len() + 5, 100),
    ] {
      let end = (offset + length).min(text.len());
      let expected = text.get(offset..end).unwrap_or_default();
      assert!(
        reader.read_at(offset as u64, length)? == expected,
        "{length} bytes at {offset}"
      );
    }
    Ok(())
  }
}
