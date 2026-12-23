//! Shards rebuilt from a local HTTP server: by range for an uncompressed
//! file, from the whole file for a compressed one, and refused when the
//! server sends other bytes.

use std::error::Error;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};

use kimquy_content::{CodecChoice, CompressionOptions};
use kimquy_erasure::{CodingParams, EncodeOptions, LayoutRecord, ShardId, ShardSink, encode_file};
use kimquy_sources::{HttpSource, Source, SourceError, group_shards};
use rustls::NamedGroup;
use rustls::server::Acceptor;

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

/// The key exchange groups an HTTPS client offers in its first message, read
/// before the certificate, which this server does not have.
fn offered_groups(listener: &TcpListener) -> Result<Vec<NamedGroup>, Box<dyn Error>> {
  let (mut stream, _) = listener.accept()?;
  let mut acceptor = Acceptor::default();
  loop {
    acceptor.read_tls(&mut stream)?;
    if let Some(accepted) = acceptor.accept().map_err(|(e, _)| e)? {
      let hello = accepted.client_hello();
      return Ok(hello.named_groups().unwrap_or_default().to_vec());
    }
  }
}

#[test]
fn https_offers_the_post_quantum_key_exchange_first() -> TestResult {
  let listener = TcpListener::bind("127.0.0.1:0")?;
  let url = format!("https://{}/file", listener.local_addr()?);
  let client = std::thread::spawn(move || HttpSource::with_local_addresses().length(&url).is_err());
  let groups = offered_groups(&listener)?;
  assert_eq!(groups.first(), Some(&NamedGroup::X25519MLKEM768));
  assert!(groups.contains(&NamedGroup::X25519));
  assert!(client.join().is_ok_and(|refused| refused));
  Ok(())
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
    block_size: None,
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
  let source = HttpSource::with_local_addresses();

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

#[test]
fn readers_of_one_compressed_file_at_once_each_get_its_shards() -> TestResult {
  let folder = tempfile::tempdir()?;
  let scratch = folder.path().join("scratch");
  let path = folder.path().join("text.txt");
  let text = "Nam quốc sơn hà Nam đế cư\n".repeat(20_000).into_bytes();
  fs::write(&path, &text)?;
  let (layout, _) = encode(&path, CodecChoice::Zstd)?;
  let url = serve(text)?;
  std::thread::scope(|scope| {
    let readers: Vec<_> = (0..4)
      .map(|_| {
        scope.spawn(|| {
          let source = HttpSource::with_local_addresses();
          (0..10).try_for_each(|_| group_shards(&source, &url, &layout, 0, &scratch).map(|_| ()))
        })
      })
      .collect();
    readers.into_iter().try_for_each(|reader| {
      reader
        .join()
        .map_err(|_| "a reader panicked".to_string())?
        .map_err(|e| e.to_string())
    })
  })?;
  Ok(())
}

/// The hosts a proxy was asked for.
type NamedHosts = Arc<Mutex<Vec<String>>>;

/// A SOCKS5 proxy that records the host each client names and connects
/// every one to `server`.
fn socks_proxy(server: String) -> Result<(String, NamedHosts), Box<dyn Error>> {
  let listener = TcpListener::bind("127.0.0.1:0")?;
  let address = listener.local_addr()?;
  let named = Arc::new(Mutex::new(Vec::new()));
  let record = Arc::clone(&named);
  std::thread::spawn(move || {
    for mut client in listener.incoming().flatten() {
      let (server, record) = (server.clone(), Arc::clone(&record));
      std::thread::spawn(move || -> std::io::Result<()> {
        let mut head = [0; 2];
        client.read_exact(&mut head)?;
        client.read_exact(&mut vec![0; usize::from(head[1])])?;
        client.write_all(&[5, 0])?;
        let mut request = [0; 5];
        client.read_exact(&mut request)?;
        // Address type 3 is a host name, with its length.
        let mut host = vec![0; usize::from(request[4])];
        client.read_exact(&mut host)?;
        client.read_exact(&mut [0; 2])?;
        if let (3, Ok(mut record)) = (request[3], record.lock()) {
          record.push(String::from_utf8_lossy(&host).into_owned());
        }
        client.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0])?;
        let upstream = TcpStream::connect(server)?;
        let (mut from, mut to) = (client.try_clone()?, upstream.try_clone()?);
        std::thread::spawn(move || std::io::copy(&mut from, &mut to));
        std::io::copy(&mut &upstream, &mut client)?;
        client.shutdown(std::net::Shutdown::Both)
      });
    }
  });
  Ok((format!("socks5h://{address}"), named))
}

#[test]
fn a_proxied_source_leaves_connections_and_name_lookups_to_the_proxy() -> TestResult {
  let body = b"Non nuoc ngan nam".to_vec();
  let url = serve(body.clone())?;
  let server = url
    .trim_start_matches("http://")
    .trim_end_matches("/file")
    .to_string();
  let (proxy, named) = socks_proxy(server)?;
  let source = HttpSource::through(&proxy)?;
  // No resolver knows this name, so only the proxy can be asked for it.
  let hidden = "http://archive.invalid/file";
  assert_eq!(source.length(hidden)?, body.len() as u64);
  let mut read = Vec::new();
  source.read(hidden, 4..8, &mut read)?;
  assert_eq!(read, &body[4..8]);
  let named = named.lock().map_err(|_| "lock")?;
  assert!(!named.is_empty() && named.iter().all(|host| host == "archive.invalid"));
  assert!(!source.exposes_address());
  // A proxy that takes addresses only would leave lookups to the node.
  assert!(HttpSource::through("socks5://127.0.0.1:9050").is_err());
  Ok(())
}

#[test]
fn a_source_on_the_public_network_calls_no_local_address() -> TestResult {
  let url = serve(b"secret".to_vec())?;
  let source = HttpSource::new();
  for local in [url.clone(), url.replace("127.0.0.1", "localhost")] {
    let refused = source.read(&local, 0..6, &mut Vec::new());
    assert!(
      matches!(refused, Err(SourceError::Unavailable(_))),
      "{local}"
    );
  }
  let mut out = Vec::new();
  HttpSource::with_local_addresses().read(&url, 0..6, &mut out)?;
  assert_eq!(out, b"secret");
  Ok(())
}
