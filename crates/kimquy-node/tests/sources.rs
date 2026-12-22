//! A group with fewer shards on holders than its data shard count is
//! rebuilt from the external source its record names.

use std::collections::BTreeSet;
use std::error::Error;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;

use kimquy_catalog::{License, PublisherParams, SourceRef};
use kimquy_erasure::CodingParams;
use kimquy_node::{FileInfo, Node, NodeConfig, Replication};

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

fn config(seeds: &[String], subscribe: Option<String>) -> Result<NodeConfig, Box<dyn Error>> {
  let mut text = format!(
    "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\ndht_per_range = 20\nseeds = {seeds:?}\n\n[storage]\nquota = \"1 GiB\"\n"
  );
  if let Some(catalog) = subscribe {
    text.push_str(&format!("\n[catalog.\"{catalog}\"]\n"));
  }
  Ok(NodeConfig::parse(&text)?)
}

fn replications(upkeeps: &[kimquy_node::Upkeep]) -> Vec<Replication> {
  upkeeps
    .iter()
    .flat_map(|u| u.replicated.iter().map(|(_, r)| r.clone()))
    .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_group_is_rebuilt_from_its_http_source() -> TestResult {
  let folders: Vec<_> = (0..3)
    .map(|_| tempfile::tempdir())
    .collect::<Result<_, _>>()?;
  let originals = tempfile::tempdir()?;
  let mut bytes = vec![0; 300_000];
  blake3::Hasher::new().finalize_xof().fill(&mut bytes);
  let path = originals.path().join("file.bin");
  fs::write(&path, &bytes)?;
  let url = serve(bytes)?;

  let publisher = Node::start(folders[0].path(), config(&[], None)?).await?;
  let catalog = publisher.publisher().create_catalog(
    "Lưu trữ",
    "takedown@example.org",
    PublisherParams {
      coding: Some(CodingParams::new(4, 4)?),
      ..PublisherParams::default()
    },
    &originals.path().join("recovery.key"),
  )?;
  let content = publisher.publisher().publish_file(
    catalog,
    &path,
    FileInfo {
      path: "file.bin".into(),
      title: "File".into(),
      media_type: None,
      license: License::Spdx("CC0-1.0".into()),
      attribution: None,
      sources: vec![SourceRef {
        scheme: "http".into(),
        id: url,
      }],
    },
  )?;
  publisher.upkeep().await?;
  let first = Node::start(
    folders[1].path(),
    config(&[publisher.network().invite()?], Some(catalog.to_string()))?,
  )
  .await?;
  for _ in 0..2 {
    publisher.upkeep().await?;
    first.upkeep().await?;
  }
  assert_eq!(first.store().shards_of(content)?.len(), 1);

  // The publisher stops: one shard of four needed is left on holders. A new
  // holder joins, and the group is rebuilt from the archive.
  publisher.shutdown().await?;
  let second = Node::start(
    folders[2].path(),
    config(&[first.network().invite()?], Some(catalog.to_string()))?,
  )
  .await?;
  let mut done = Vec::new();
  for _ in 0..3 {
    done.push(first.upkeep().await?);
    done.push(second.upkeep().await?);
  }
  let replications = replications(&done);
  assert!(
    replications.iter().any(|r| r.from_sources > 0),
    "{replications:?}"
  );
  let live: BTreeSet<u16> = [&first, &second]
    .iter()
    .flat_map(|n| n.store().shards_of(content).unwrap_or_default())
    .map(|id| id.index)
    .collect();
  assert!(live.len() >= 2, "{live:?}");
  for node in [first, second] {
    node.shutdown().await?;
  }
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_source_is_read_at_its_rate() -> TestResult {
  let work = tempfile::tempdir()?;
  let mut bytes = vec![0; 5 << 20];
  blake3::Hasher::new().finalize_xof().fill(&mut bytes);
  let path = work.path().join("file.bin");
  fs::write(&path, &bytes)?;
  let url = serve(bytes.clone())?;
  let publisher_folder = tempfile::tempdir()?;
  let publisher = Node::start(publisher_folder.path(), config(&[], None)?).await?;
  let catalog = publisher.publisher().create_catalog(
    "Lưu trữ",
    "takedown@example.org",
    PublisherParams {
      coding: Some(CodingParams::new(2, 2)?),
      create_torrent: Some(false),
      ..PublisherParams::default()
    },
    &work.path().join("recovery.key"),
  )?;
  let content = publisher.publisher().publish_file(
    catalog,
    &path,
    FileInfo {
      path: "file.bin".into(),
      title: "File".into(),
      media_type: None,
      license: License::Spdx("CC0-1.0".into()),
      attribution: None,
      sources: vec![SourceRef {
        scheme: "http".into(),
        id: url,
      }],
    },
  )?;
  publisher.upkeep().await?;

  // A reader that keeps nothing and has no patience with holders limits the
  // archive to 2 MiB/s. The publisher stays, since looking for a holder that
  // is gone takes longer than the limit does. The file is three groups of 2, 2 and 1 MiB, so the third may
  // begin two seconds after the first, however slow the machine is.
  let folder = tempfile::tempdir()?;
  let reader = Node::start(
    folder.path(),
    NodeConfig::parse(&format!(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\nseeds = [\"{}\"]\n\n[sources]\nhttp.rate = \"2 MiB\"\nreader_wait = 0\nreader_min_rate = \"1 TiB\"\n\n[catalog.\"{catalog}\"]\nstorage.quota = 0\n",
      publisher.network().invite()?
    ))?,
  )
  .await?;
  reader.upkeep().await?;

  let out = folder.path().join("out.bin");
  let start = std::time::Instant::now();
  let report = reader.read(content, &out).await?;
  let took = start.elapsed();
  assert_eq!(fs::read(&out)?, bytes);
  assert_eq!(report.from_sources, 3, "{report:?}");
  assert!(took >= std::time::Duration::from_secs(2), "{took:?}");
  reader.shutdown().await?;
  publisher.shutdown().await?;
  Ok(())
}
