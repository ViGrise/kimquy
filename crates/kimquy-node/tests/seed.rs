//! A publisher with `bittorrent.seed` creates the torrent of each file it
//! publishes, lists it in the record and seeds it, until the file leaves the
//! catalog.

use std::error::Error;
use std::fs;
use std::sync::Arc;

use kimquy_bittorrent::{BitTorrentClient, BitTorrentOptions, BitTorrentSource};
use kimquy_catalog::{License, PublisherParams, RemovalReason};
use kimquy_node::{FileInfo, Node, NodeConfig};
use kimquy_sources::Source;

type TestResult = Result<(), Box<dyn Error>>;

#[tokio::test(flavor = "multi_thread")]
async fn a_publisher_seeds_the_torrent_of_its_file() -> TestResult {
  let work = tempfile::tempdir()?;
  let folder = tempfile::tempdir()?;
  let node = Node::start(
    folder.path(),
    NodeConfig::parse(
      "[network]\nbind = \"127.0.0.1:0\"\n\n[bittorrent]\nseed = true\nbind = \"127.0.0.1:0\"\n",
    )?,
  )
  .await?;
  let catalog = node.publisher().create_catalog(
    "Văn",
    "takedown@example.org",
    PublisherParams::default(),
    &work.path().join("recovery.key"),
  )?;
  let path = work.path().join("van.txt");
  let text = "Văn hay chẳng luận đặt dài.\n".repeat(80_000).into_bytes();
  fs::write(&path, &text)?;
  let content = node.publisher().publish_file(
    catalog,
    &path,
    FileInfo {
      path: "van.txt".into(),
      title: "Văn".into(),
      media_type: None,
      license: License::Spdx("CC0-1.0".into()),
      attribution: None,
      sources: vec![],
    },
  )?;
  let btih = {
    let head = node.catalogs().head(&catalog)?.ok_or("no head")?;
    let (_, roots) = head.verify()?;
    let branch: kimquy_catalog::Branch =
      kimquy_catalog::Branch::load(&node.catalogs().nodes(), &roots[0])?;
    let record = branch.entries().get(&content.0).ok_or("no record")?.clone();
    record
      .sources
      .iter()
      .find(|s| s.scheme == "btih")
      .ok_or("the record lists no torrent")?
      .id
      .clone()
  };
  assert_eq!(node.upkeep().await?.seeding, 1);

  // A BitTorrent client that knows only the publisher reads the file.
  let peer = node
    .bittorrent_addr()
    .ok_or("the node does not accept peers")?;
  let reader = Arc::new(BitTorrentSource::new(Arc::new(BitTorrentClient::new(
    BitTorrentOptions {
      folder: work.path().join("reader"),
      dht: false,
      peers: vec![peer],
      listen: None,
      upload_rate: 0,
      download_rate: 0,
    },
    tokio::runtime::Handle::current(),
  ))));
  let length = text.len() as u64;
  let read = tokio::task::spawn_blocking(move || {
    let mut out = Vec::new();
    reader.read(&btih, 0..length, &mut out).map(|()| out)
  })
  .await??;
  assert_eq!(read, text);

  node
    .publisher()
    .unpublish_file(catalog, content, RemovalReason::Error, None)?;
  assert_eq!(node.upkeep().await?.seeding, 0);
  node.shutdown().await?;
  Ok(())
}
