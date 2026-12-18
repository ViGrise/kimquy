//! Shards rebuilt from a local HTTP server: by range for an uncompressed
//! file, from the whole file for a compressed one, and refused when the
//! server sends other bytes.

use std::error::Error;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;

use kimquy_content::{CodecChoice, CompressionOptions};
use kimquy_erasure::{CodingParams, EncodeOptions, LayoutRecord, ShardId, ShardSink, encode_file};
use kimquy_sources::{HttpSource, Source, SourceError, group_shards};

type TestResult = Result<(), Box<dyn Error>>;

/// Serves `body` to every request, honoring one `Range: bytes=a-b` header.
fn serve(body: Vec<u8>) -> Result<String, Box<dyn Error>> {
  let listener = TcpListener::bind("127.0.0.1:0")?;
  let address = listener.local_addr()?;
  let body = Arc::new(body);
  std::thread::spawn(move || {
    for stream in listener.incoming().flatten() {
      let body = Arc::clone(&body);
      std::thread::spawn(move || {
        let mut reader = BufReader::new(&stream);
        let (mut method, mut range) = (String::new(), None);
        let mut line = String::new();
        while reader.read_line(&mut line).is_ok_and(|n| n > 0) && line != "\r\n" {
          if method.is_empty() {
            method = line.split(' ').next().unwrap_or_default().to_string();
          }
          if let Some(value) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
            let (a, b) = value.trim().split_once('-').unwrap_or(("0", "0"));
            range = Some((
              a.parse::<usize>().unwrap_or(0),
              b.parse::<usize>().unwrap_or(0) + 1,
            ));
          }
          line.clear();
        }
        let (status, part) = match range {
          Some((a, b)) => ("206 Partial Content", &body[a..b.min(body.len())]),
          None => ("200 OK", &body[..]),
        };
        let mut stream = &stream;
        let _ = write!(
          stream,
          "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
          if method == "HEAD" {
            body.len()
          } else {
            part.len()
          }
        );
        if method != "HEAD" {
          let _ = stream.write_all(part);
        }
      });
    }
  });
  Ok(format!("http://{address}/file"))
}

struct Keep(Vec<(ShardId, Vec<u8>)>);

impl ShardSink for Keep {
  fn put(&mut self, id: ShardId, shard: &[u8]) -> std::io::Result<()> {
    self.0.push((id, shard.to_vec()));
    Ok(())
  }
}

fn encode(file: &Path, choice: CodecChoice) -> Result<(LayoutRecord, Keep), Box<dyn Error>> {
  let mut keep = Keep(Vec::new());
  let options = EncodeOptions {
    coding: CodingParams::new(4, 4)?,
    compression: CompressionOptions {
      choice,
      level: 3,
      ..CompressionOptions::default()
    },
  };
  let stored = file.with_extension("zst");
  let encoded = encode_file(file, &stored, &options, &mut keep)?;
  Ok((encoded.layout, keep))
}

#[test]
fn shards_from_http_match_the_layout_or_are_refused() -> TestResult {
  let folder = tempfile::tempdir()?;
  let scratch = folder.path().join("scratch");
  let source = HttpSource::new();

  // An uncompressed file of two groups: the second group is read by range.
  let noise_path = folder.path().join("noise.bin");
  let mut noise = vec![0; 5 * 1024 * 1024];
  blake3::Hasher::new().finalize_xof().fill(&mut noise);
  fs::write(&noise_path, &noise)?;
  let (layout, kept) = encode(&noise_path, CodecChoice::None)?;
  let url = serve(noise.clone())?;
  assert_eq!(source.length(&url)?, noise.len() as u64);
  let shards = group_shards(&source, &url, &layout, 1, &scratch)?;
  let expected: Vec<&Vec<u8>> = kept
    .0
    .iter()
    .filter(|(id, _)| id.group == 1)
    .map(|(_, s)| s)
    .collect();
  assert_eq!(shards.iter().collect::<Vec<_>>(), expected);

  // A compressed file is fetched whole and encoded again.
  let text_path = folder.path().join("text.txt");
  let text = "Nam quốc sơn hà Nam đế cư\n".repeat(20_000).into_bytes();
  fs::write(&text_path, &text)?;
  let (layout, kept) = encode(&text_path, CodecChoice::Zstd)?;
  let shards = group_shards(&source, &serve(text.clone())?, &layout, 0, &scratch)?;
  assert_eq!(
    shards,
    kept.0.into_iter().map(|(_, s)| s).collect::<Vec<_>>()
  );
  assert!(
    fs::read_dir(&scratch)?.next().is_none(),
    "scratch files are removed"
  );

  // A server with one changed byte is refused, whole or by range.
  let mut forged = text.clone();
  forged[100] ^= 1;
  assert!(matches!(
    group_shards(&source, &serve(forged)?, &layout, 0, &scratch),
    Err(SourceError::Mismatch)
  ));
  let (layout, _) = encode(&noise_path, CodecChoice::None)?;
  let mut forged = noise;
  forged[4 * 1024 * 1024 + 5] ^= 1;
  assert!(matches!(
    group_shards(&source, &serve(forged)?, &layout, 1, &scratch),
    Err(SourceError::Mismatch)
  ));
  Ok(())
}
