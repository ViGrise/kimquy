//! A node reads a file from holders, and from the file's external source
//! once no holder is left.

use std::error::Error;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;

use kimquy_catalog::{License, PublisherParams, SourceRef};
use kimquy_content::ContentId;
use kimquy_erasure::CodingParams;
use kimquy_node::{FileInfo, Node, NodeConfig};

type TestResult = Result<(), Box<dyn Error>>;

/// Serves `body` over HTTP, honoring one `Range: bytes=a-b` header.
fn serve(body: Vec<u8>) -> Result<String, Box<dyn Error>> {
  let listener = TcpListener::bind("127.0.0.1:0")?;
  let address = listener.local_addr()?;
  let body = Arc::new(body);
  std::thread::spawn(move || {
    for stream in listener.incoming().flatten() {
      let body = Arc::clone(&body);
      std::thread::spawn(move || {
        let mut reader = BufReader::new(&stream);
        let mut range = None;
        let mut line = String::new();
        while reader.read_line(&mut line).is_ok_and(|n| n > 0) && line != "\r\n" {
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
          part.len()
        );
        let _ = stream.write_all(part);
      });
    }
  });
  Ok(format!("http://{address}/archive/file.bin"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reader_gets_a_file_from_holders_then_from_its_source() -> TestResult {
  let publisher_folder = tempfile::tempdir()?;
  let reader_folder = tempfile::tempdir()?;
  let work = tempfile::tempdir()?;
  let text = "Nước chảy đá mòn.\n".repeat(40_000).into_bytes();
  let path = work.path().join("tuc-ngu.txt");
  fs::write(&path, &text)?;

  let publisher = Node::start(
    publisher_folder.path(),
    NodeConfig::parse("[network]\nbind = \"127.0.0.1:0\"\n\n[storage]\nquota = \"1 GiB\"\n")?,
  )
  .await?;
  let catalog = publisher.publisher().create_catalog(
    "Tục ngữ",
    "takedown@example.org",
    PublisherParams {
      coding: Some(CodingParams::new(4, 4)?),
      ..PublisherParams::default()
    },
    &work.path().join("recovery.key"),
  )?;
  let content = publisher.publisher().publish_file(
    catalog,
    &path,
    FileInfo {
      path: "tuc-ngu.txt".into(),
      title: "Tục ngữ".into(),
      media_type: None,
      license: License::Spdx("CC0-1.0".into()),
      attribution: None,
      sources: vec![SourceRef {
        scheme: "http".into(),
        id: serve(text.clone())?,
      }],
    },
  )?;
  publisher.upkeep().await?;

  // A reader that follows the catalog without holding content.
  let reader = Node::start(
    reader_folder.path(),
    NodeConfig::parse(&format!(
      "[network]\nbind = \"127.0.0.1:0\"\nseeds = [\"{}\"]\n\n[catalog.\"{catalog}\"]\nstorage.quota = 0\n",
      publisher.network().invite()?
    ))?,
  )
  .await?;
  reader.upkeep().await?;
  let first = work.path().join("first.txt");
  let report = reader.read(content, &first).await?;
  assert_eq!(fs::read(&first)?, text);
  assert!(
    report.from_holders >= 4 && report.from_sources == 0,
    "{report:?}"
  );
  assert!(
    reader.read(content, &first).await.is_err(),
    "an existing file is never overwritten"
  );
  assert!(
    reader
      .read(ContentId([9; 32]), &work.path().join("unlisted"))
      .await
      .is_err()
  );

  publisher.shutdown().await?;
  let second = work.path().join("second.txt");
  let report = reader.read(content, &second).await?;
  assert_eq!(fs::read(&second)?, text);
  assert_eq!(report.from_sources, 1, "{report:?}");
  assert!(!work.path().join("second.txt.kimquy-part").exists());
  reader.shutdown().await?;
  Ok(())
}
