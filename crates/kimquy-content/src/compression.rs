//! Preparing the stored stream of a file: the original bytes, or a seekable
//! zstd encoding of them when that saves enough space.

use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use zeekstd::{EncodeOptions, FrameSizePolicy};

use crate::{ContentError, ContentId, FRAME_SIZE};

/// How a file's bytes are stored. Recorded in the layout record so readers
/// decode the stream and healers can produce the same bytes again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Codec {
  /// The stored stream is the original file.
  None,
  /// The stored stream is the zstd seekable format, one frame per
  /// [`FRAME_SIZE`] of original data.
  ZstdSeekable {
    /// Version of libzstd that produced the stream, such as `1.6.0`.
    library_version: String,
    /// zstd compression level.
    level: i32,
    /// Original bytes per frame.
    frame_size: u32,
  },
}

/// The publisher's choice of codec for a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodecChoice {
  /// Compress, and keep the result only if it saves the minimum.
  Auto,
  /// Store the original bytes.
  None,
  /// Always store the compressed stream.
  Zstd,
}

/// Publisher parameters for compression (`compression.*` in `docs/configuration.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompressionOptions {
  /// Which codec to use.
  pub choice: CodecChoice,
  /// zstd compression level.
  pub level: i32,
  /// With [`CodecChoice::Auto`], the share of the original size, in percent,
  /// that compression must save for the compressed stream to be kept.
  pub min_saving_percent: u8,
}

impl Default for CompressionOptions {
  fn default() -> Self {
    Self {
      choice: CodecChoice::Auto,
      level: 19,
      min_saving_percent: 10,
    }
  }
}

impl CompressionOptions {
  fn validate(&self) -> Result<(), ContentError> {
    let levels = zstd::zstd_safe::min_c_level()..=zstd::zstd_safe::max_c_level();
    if !levels.contains(&self.level) {
      return Err(ContentError::InvalidOptions(format!(
        "zstd level {} is outside {}..={}",
        self.level,
        levels.start(),
        levels.end()
      )));
    }
    if self.min_saving_percent > 100 {
      return Err(ContentError::InvalidOptions(format!(
        "minimum saving {}% is above 100%",
        self.min_saving_percent
      )));
    }
    Ok(())
  }
}

/// The bytes that get grouped and erasure-coded for one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredStream {
  /// Hash of the original file.
  pub content_id: ContentId,
  /// Length of the original file.
  pub original_len: u64,
  /// How the stored stream encodes the original.
  pub codec: Codec,
  /// Where the stored stream is: the original file, or the compressed file.
  pub path: PathBuf,
  /// Length of the stored stream.
  pub len: u64,
}

/// Hashes `original` and, unless the options say otherwise, compresses it to
/// `compressed_path` in the same pass. Keeps the compressed file only when the
/// options call for it; otherwise removes it and stores the original.
pub fn prepare_stored_stream(
  original: &Path,
  compressed_path: &Path,
  options: &CompressionOptions,
) -> Result<StoredStream, ContentError> {
  options.validate()?;
  let original_len = fs::metadata(original)?.len();
  let skip_compression = options.choice == CodecChoice::None
    || (options.choice == CodecChoice::Auto && original_len == 0);
  if skip_compression {
    return Ok(StoredStream {
      content_id: ContentId::of_file(original)?,
      original_len,
      codec: Codec::None,
      path: original.to_path_buf(),
      len: original_len,
    });
  }

  let (content_id, compressed_len) = hash_and_compress(original, compressed_path, options.level)?;
  let saving_needed = u128::from(original_len) * u128::from(options.min_saving_percent);
  let saved = u128::from(original_len.saturating_sub(compressed_len)) * 100;
  let keep =
    options.choice == CodecChoice::Zstd || saved >= saving_needed && compressed_len < original_len;
  if !keep {
    fs::remove_file(compressed_path)?;
    return Ok(StoredStream {
      content_id,
      original_len,
      codec: Codec::None,
      path: original.to_path_buf(),
      len: original_len,
    });
  }
  Ok(StoredStream {
    content_id,
    original_len,
    codec: zstd_codec(options.level),
    path: compressed_path.to_path_buf(),
    len: compressed_len,
  })
}

fn zstd_codec(level: i32) -> Codec {
  Codec::ZstdSeekable {
    library_version: zstd::zstd_safe::version_string().to_string(),
    level,
    frame_size: FRAME_SIZE as u32,
  }
}

/// The encoder settings of every compressed stored stream. Publishing and
/// regenerating a stream both use them, so both produce the same bytes.
pub(crate) fn encode_options(level: i32) -> EncodeOptions<'static> {
  EncodeOptions::new()
    .compression_level(level)
    .frame_size_policy(FrameSizePolicy::Uncompressed(FRAME_SIZE as u32))
}

fn hash_and_compress(
  original: &Path,
  compressed_path: &Path,
  level: i32,
) -> Result<(ContentId, u64), ContentError> {
  let mut input = File::open(original)?;
  let output = BufWriter::new(File::create(compressed_path)?);
  let mut encoder = encode_options(level)
    .into_encoder(output)
    .map_err(|e| ContentError::Zstd(e.to_string()))?;
  let mut hasher = blake3::Hasher::new();
  let mut buf = vec![0u8; FRAME_SIZE];
  loop {
    let n = input.read(&mut buf)?;
    if n == 0 {
      break;
    }
    hasher.update(&buf[..n]);
    encoder.write_all(&buf[..n])?;
  }
  let compressed_len = encoder
    .finish()
    .map_err(|e| ContentError::Zstd(e.to_string()))?;
  Ok((ContentId(*hasher.finalize().as_bytes()), compressed_len))
}

/// What decoding a stored stream produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decoded {
  /// Hash of the original bytes written.
  pub content_id: ContentId,
  /// Number of original bytes written.
  pub len: u64,
}

/// Writes the original bytes that the stored stream encodes to `out`, and
/// fails once they are more than `original_len`.
pub fn decode_stored_stream(
  codec: &Codec,
  original_len: u64,
  mut stored: impl Read,
  out: impl Write,
) -> Result<Decoded, ContentError> {
  let mut writer = OriginalWriter::new(codec, original_len, out)?;
  io::copy(&mut stored, &mut writer)?;
  writer.finish()
}

/// Takes stored-stream bytes in order and writes the original bytes to an
/// inner writer, hashing them on the way, so a file can be decoded and checked
/// against its ContentID while its groups are rebuilt one after another.
pub struct OriginalWriter<W: Write> {
  inner: Inner<W>,
}

enum Inner<W: Write> {
  Plain(HashingWriter<W>),
  Zstd(zstd::stream::write::Decoder<'static, HashingWriter<W>>),
}

impl<W: Write> OriginalWriter<W> {
  /// Starts decoding a stream stored with `codec` into `out`. Writing fails
  /// once the original is longer than `original_len`, since a short stream
  /// from a stranger may decode to more bytes than any disk has.
  pub fn new(codec: &Codec, original_len: u64, out: W) -> Result<Self, ContentError> {
    let hashing = HashingWriter {
      most: original_len,
      inner: out,
      hasher: blake3::Hasher::new(),
      len: 0,
    };
    let inner = match codec {
      Codec::None => Inner::Plain(hashing),
      Codec::ZstdSeekable { .. } => Inner::Zstd(zstd::stream::write::Decoder::new(hashing)?),
    };
    Ok(Self { inner })
  }

  /// Ends the stream and returns the hash and length of the original bytes.
  pub fn finish(self) -> Result<Decoded, ContentError> {
    let mut hashing = match self.inner {
      Inner::Plain(hashing) => hashing,
      Inner::Zstd(mut decoder) => {
        decoder.flush()?;
        decoder.into_inner()
      }
    };
    hashing.inner.flush()?;
    Ok(Decoded {
      content_id: ContentId(*hashing.hasher.finalize().as_bytes()),
      len: hashing.len,
    })
  }
}

impl<W: Write> Write for OriginalWriter<W> {
  fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
    match &mut self.inner {
      Inner::Plain(w) => w.write(buf),
      Inner::Zstd(w) => w.write(buf),
    }
  }

  fn flush(&mut self) -> io::Result<()> {
    match &mut self.inner {
      Inner::Plain(w) => w.flush(),
      Inner::Zstd(w) => w.flush(),
    }
  }
}

struct HashingWriter<W> {
  inner: W,
  /// Bytes the original has.
  most: u64,
  hasher: blake3::Hasher,
  len: u64,
}

impl<W: Write> Write for HashingWriter<W> {
  fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
    if self.len + buf.len() as u64 > self.most {
      return Err(io::Error::other(
        "the original is longer than its layout says",
      ));
    }
    let n = self.inner.write(buf)?;
    self.hasher.update(&buf[..n]);
    self.len += n as u64;
    Ok(n)
  }

  fn flush(&mut self) -> io::Result<()> {
    self.inner.flush()
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::error::Error;

  fn write(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    let path = dir.join(name);
    fs::write(&path, bytes)?;
    Ok(path)
  }

  fn roundtrip(stream: &StoredStream) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut out = Vec::new();
    let decoded = decode_stored_stream(
      &stream.codec,
      stream.original_len,
      File::open(&stream.path)?,
      &mut out,
    )?;
    assert_eq!(decoded.content_id, stream.content_id);
    assert_eq!(decoded.len, stream.original_len);
    Ok(out)
  }

  #[test]
  fn text_is_compressed_and_decodes_to_the_original() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let text = b"Kim Quy carries the steles of the Temple of Literature. ".repeat(40_000);
    let original = write(dir.path(), "book.txt", &text)?;
    let stream =
      prepare_stored_stream(&original, &dir.path().join("book.zst"), &Default::default())?;
    assert!(matches!(stream.codec, Codec::ZstdSeekable { .. }));
    assert!(stream.len < stream.original_len / 10);
    assert_eq!(stream.content_id, ContentId::of_reader(&text[..])?);
    assert_eq!(roundtrip(&stream)?, text);
    Ok(())
  }

  #[test]
  fn a_stream_that_decodes_to_more_than_it_says_is_cut_off() -> Result<(), Box<dyn Error>> {
    let bomb = zstd::encode_all(io::repeat(0).take(256 << 20), 19)?;
    assert!(bomb.len() < 1 << 20);
    let codec = Codec::ZstdSeekable {
      library_version: String::new(),
      level: 19,
      frame_size: FRAME_SIZE as u32,
    };
    let mut out = Vec::new();
    assert!(decode_stored_stream(&codec, 1000, &bomb[..], &mut out).is_err());
    assert!(out.len() <= 1000, "{} bytes", out.len());
    Ok(())
  }

  #[test]
  fn incompressible_data_is_stored_as_it_is() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let mut noise = vec![0u8; 3 * FRAME_SIZE];
    blake3::Hasher::new()
      .update(b"noise")
      .finalize_xof()
      .fill(&mut noise);
    let original = write(dir.path(), "noise.bin", &noise)?;
    let compressed = dir.path().join("noise.zst");
    let stream = prepare_stored_stream(&original, &compressed, &Default::default())?;
    assert_eq!(stream.codec, Codec::None);
    assert_eq!(stream.path, original);
    assert!(!compressed.exists());
    assert_eq!(roundtrip(&stream)?, noise);
    Ok(())
  }

  #[test]
  fn rejects_levels_zstd_does_not_have() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let original = write(dir.path(), "a.txt", b"a")?;
    let options = CompressionOptions {
      level: 99,
      ..Default::default()
    };
    let result = prepare_stored_stream(&original, &dir.path().join("a.zst"), &options);
    assert!(matches!(result, Err(ContentError::InvalidOptions(_))));
    Ok(())
  }
}
