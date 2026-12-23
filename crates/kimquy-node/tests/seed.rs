//! A publisher with `bittorrent.seed` creates the torrent of each file it
//! publishes, lists it in the record and seeds it, until the file leaves the
//! catalog. A holder of shards seeds the pieces they are.

use std::error::Error;
use std::fs;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use kimquy_bittorrent::{BitTorrentClient, BitTorrentOptions, BitTorrentSource, torrent_of_file};
use kimquy_catalog::{License, PublisherParams, RemovalReason};
use kimquy_content::BlockSize;
use kimquy_erasure::CodingParams;
use kimquy_node::{FileInfo, Flow, Node, NodeConfig, Route};
use kimquy_sources::Source;

const PIECE_LEN: usize = BlockSize::MIN.bytes();

type TestResult = Result<(), Box<dyn Error>>;

#[tokio::test(flavor = "multi_thread")]
async fn a_publisher_seeds_the_torrent_of_its_file() -> TestResult {
  let work = tempfile::tempdir()?;
  let folder = tempfile::tempdir()?;
  let node = Node::start(
    folder.path(),
    NodeConfig::parse(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n\n[bittorrent]\nseed = true\nbind = \"127.0.0.1:0\"\n",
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
      // Slow enough that the node is seen to seed.
      download_rate: 1 << 20,
    },
    tokio::runtime::Handle::current(),
  ))));
  let length = text.len() as u64;
  let read = tokio::task::spawn_blocking(move || {
    let mut out = Vec::new();
    reader.read(&btih, 0..length, &mut out).map(|()| out)
  });
  // The node's client is in the Mainline DHT, where strangers find it, too.
  let reader_at = Some(Route::Direct(Ipv4Addr::LOCALHOST.into()));
  let mut seeding = None;
  while !read.is_finished() {
    tokio::time::sleep(Duration::from_millis(100)).await;
    let details = node.file_transfer(content, Flow::Seeding)?;
    // The rate outlasts the peer, which leaves as soon as it has the file.
    let seen =
      details.filter(|d| d.transfer.up > 0 && d.peers.iter().any(|p| p.route == reader_at));
    seeding = seen.or(seeding);
  }
  let seeding = seeding.ok_or("the node was never seen to seed")?;
  let readers: Vec<_> = seeding
    .peers
    .iter()
    .filter(|p| p.route == reader_at)
    .collect();
  assert_eq!(readers.len(), 1, "{seeding:?}");
  assert_eq!(readers[0].public_key, None);
  assert_eq!(read.await??, text);

  node
    .publisher()
    .unpublish_file(catalog, content, RemovalReason::Error, None)?;
  assert_eq!(node.upkeep().await?.seeding, 0);
  node.shutdown().await?;
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shard_holder_seeds_the_pieces_it_holds() -> TestResult {
  let work = tempfile::tempdir()?;
  let folder = tempfile::tempdir()?;
  let publisher = Node::start(
    folder.path(),
    NodeConfig::parse(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n\n[storage]\nquota = \"1 GiB\"\n\n[bittorrent]\nseed = true\nbind = \"127.0.0.1:0\"\n",
    )?,
  )
  .await?;
  let catalog = publisher.publisher().create_catalog(
    "Âm thanh",
    "takedown@example.org",
    PublisherParams {
      coding: Some(CodingParams::new(1, 1)?),
      ..PublisherParams::default()
    },
    &work.path().join("recovery.key"),
  )?;
  // Noise does not compress, so the file is stored as it is. Each of its 20
  // full groups is one data shard and one parity shard.
  let mut noise = vec![0; 20 * PIECE_LEN + 77];
  blake3::Hasher::new().finalize_xof().fill(&mut noise);
  let path = work.path().join("noise.bin");
  fs::write(&path, &noise)?;
  let content = publisher.publisher().publish_file(
    catalog,
    &path,
    FileInfo {
      path: "noise.bin".into(),
      title: "Noise".into(),
      media_type: None,
      license: License::Spdx("CC0-1.0".into()),
      attribution: None,
      sources: vec![],
    },
  )?;
  assert_eq!(publisher.upkeep().await?.seeding, 1);
  let swarm = publisher
    .bittorrent_addr()
    .ok_or("the publisher does not accept peers")?;

  let held = tempfile::tempdir()?;
  let holder = Node::start(
    held.path(),
    NodeConfig::parse(&format!(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\nseeds = [\"{}\"]\n\n[bittorrent]\nseed = true\nbind = \"127.0.0.1:0\"\npeers = [\"{swarm}\"]\n\n[catalog.\"{catalog}\"]\nstorage.quota = \"1 GiB\"\n",
      publisher.network().invite()?
    ))?,
  )
  .await?;
  // The holder takes its shards, fetches the torrent, then seeds.
  let mut seeding = 0;
  for _ in 0..40 {
    seeding = holder.upkeep().await?.seeding;
    if seeding == 1 {
      break;
    }
    tokio::time::sleep(Duration::from_millis(250)).await;
  }
  assert_eq!(seeding, 1);
  publisher.shutdown().await?;

  let pieces: Vec<usize> = holder
    .store()
    .shards_of(content)?
    .iter()
    .filter(|id| id.index == 0 && id.group < 20)
    .map(|id| id.group as usize)
    .collect();
  let (first, last) = (pieces[0], pieces[pieces.len() - 1]);
  let torrent = torrent_of_file(&path, &content.to_string(), BlockSize::MIN)?;
  let peer = holder
    .bittorrent_addr()
    .ok_or("the holder does not accept peers")?;
  let reader = BitTorrentSource::new(Arc::new(BitTorrentClient::new(
    BitTorrentOptions {
      folder: work.path().join("reader"),
      dht: false,
      peers: vec![peer],
      listen: None,
      upload_rate: 0,
      download_rate: 0,
    },
    tokio::runtime::Handle::current(),
  )));
  let read = tokio::task::spawn_blocking(move || {
    let mut out = Vec::new();
    for piece in [first, last] {
      let start = (piece * PIECE_LEN) as u64;
      reader.read(&torrent.btih(), start..start + PIECE_LEN as u64, &mut out)?;
    }
    Ok::<_, kimquy_sources::SourceError>(out)
  })
  .await??;
  let expected = [first, last]
    .map(|piece| &noise[piece * PIECE_LEN..(piece + 1) * PIECE_LEN])
    .concat();
  assert!(read == expected, "the pieces differ from the file");
  holder.shutdown().await?;
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_read_from_a_swarm_is_seeded_until_enough_is_given_back() -> TestResult {
  // The shards of noise are pieces of its torrent.
  let mut noise = vec![0; 8 * PIECE_LEN];
  blake3::Hasher::new().finalize_xof().fill(&mut noise);
  gives_back(&noise).await?;
  // Those of a text are not, because it is stored compressed.
  let text: String = (0..60_000).map(|n| format!("Dòng {n}.\n")).collect();
  gives_back(text.as_bytes()).await
}

/// A node that reads `file` from a swarm gives as many bytes back to it.
async fn gives_back(file: &[u8]) -> TestResult {
  let work = tempfile::tempdir()?;
  let folder = tempfile::tempdir()?;
  let publisher = Node::start(
    folder.path(),
    NodeConfig::parse(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n\n[storage]\nquota = \"1 GiB\"\n\n[bittorrent]\nseed = true\nbind = \"127.0.0.1:0\"\n",
    )?,
  )
  .await?;
  let catalog = publisher.publisher().create_catalog(
    "Âm thanh",
    "takedown@example.org",
    PublisherParams {
      coding: Some(CodingParams::new(2, 2)?),
      ..PublisherParams::default()
    },
    &work.path().join("recovery.key"),
  )?;
  let path = work.path().join("noise.bin");
  fs::write(&path, file)?;
  let content = publisher.publisher().publish_file(
    catalog,
    &path,
    FileInfo {
      path: "noise.bin".into(),
      title: "Noise".into(),
      media_type: None,
      license: License::Spdx("CC0-1.0".into()),
      attribution: None,
      sources: vec![],
    },
  )?;
  assert_eq!(publisher.upkeep().await?.seeding, 1);
  let swarm = publisher
    .bittorrent_addr()
    .ok_or("the publisher does not accept peers")?;

  // This node follows the catalog without space and does not seed it. It
  // has no patience with holders, so it reads from the swarm.
  let folder = tempfile::tempdir()?;
  let node = Node::start(
    folder.path(),
    NodeConfig::parse(&format!(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\nseeds = [\"{}\"]\n\n[sources]\nbittorrent.enabled = true\nreader_wait = 0\nreader_min_rate = \"1 TiB\"\n\n[bittorrent]\nbind = \"127.0.0.1:0\"\npeers = [\"{swarm}\"]\n\n[catalog.\"{catalog}\"]\nstorage.quota = 0\n",
      publisher.network().invite()?
    ))?,
  )
  .await?;
  assert_eq!(node.upkeep().await?.seeding, 0);
  let report = node.read(content, &work.path().join("read.bin")).await?;
  assert_eq!(report.from_holders, 0, "{report:?}");
  let mut seeding = 0;
  for _ in 0..40 {
    seeding = node.upkeep().await?.seeding;
    if seeding == 1 {
      break;
    }
    tokio::time::sleep(Duration::from_millis(250)).await;
  }
  assert_eq!(seeding, 1);
  publisher.shutdown().await?;

  let peer = node
    .bittorrent_addr()
    .ok_or("the node does not accept peers")?;
  let torrent = torrent_of_file(&path, &content.to_string(), BlockSize::MIN)?;
  let reader = BitTorrentSource::new(Arc::new(BitTorrentClient::new(
    BitTorrentOptions {
      folder: work.path().join("reader"),
      dht: false,
      peers: vec![peer],
      listen: None,
      upload_rate: 0,
      download_rate: 0,
    },
    tokio::runtime::Handle::current(),
  )));
  let length = file.len() as u64;
  let read = tokio::task::spawn_blocking(move || {
    let mut out = Vec::new();
    reader
      .read(&torrent.btih(), 0..length, &mut out)
      .map(|()| out)
  })
  .await??;
  assert!(read == file, "the bytes differ from the file");
  // It gave as much as it took.
  assert_eq!(node.upkeep().await?.seeding, 0);
  node.shutdown().await?;
  Ok(())
}
