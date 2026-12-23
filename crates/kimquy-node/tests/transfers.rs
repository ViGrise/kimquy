//! A holder fetches the shards of several groups side by side, as many as
//! `healing.transfers` says, and stays within its quota as it does. A reader
//! fetches shards side by side, too, and asks again for one it did not get.

use std::collections::HashSet;
use std::error::Error;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kimquy_catalog::{CatalogId, License, PublisherParams};
use kimquy_content::ContentId;
use kimquy_erasure::{CodingParams, HeldShards, ShardId};
use kimquy_net::{AddressMode, NetConfig, Network, Provider};
use kimquy_node::locate::Location;
use kimquy_node::{
  Catalogs, FileInfo, Node, NodeConfig, NodeProvider, publish_catalog, sync_catalog,
};
use kimquy_store::{Owner, Store};

type TestResult = Result<(), Box<dyn Error>>;

const NETWORK: &str =
  "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\ndht_per_range = 20\n";
const FILES: usize = 24;
/// Bytes of each file, and of each of its shards with one data shard.
const LEN: usize = 5_000;

/// Serves a store and takes a while over each shard.
struct Slow {
  provider: NodeProvider,
  /// Whether it fails to send each shard the first time, and those it has.
  fails_once: bool,
  failed: Mutex<HashSet<ShardId>>,
  /// Shards asked for at the moment, and the most at any.
  now: AtomicUsize,
  most: Arc<AtomicUsize>,
}

impl Provider for Slow {
  fn object(&self, hash: &[u8; 32]) -> io::Result<Option<Vec<u8>>> {
    self.provider.object(hash)
  }

  fn shard(&self, id: ShardId) -> io::Result<Option<Vec<u8>>> {
    let now = self.now.fetch_add(1, Ordering::SeqCst) + 1;
    self.most.fetch_max(now, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(50));
    self.now.fetch_sub(1, Ordering::SeqCst);
    let mut failed = self
      .failed
      .lock()
      .map_err(|_| io::Error::other("poisoned"))?;
    if self.fails_once && failed.insert(id) {
      return Ok(None);
    }
    self.provider.shard(id)
  }

  fn shard_size(&self, id: ShardId) -> Option<usize> {
    self.provider.shard_size(id)
  }

  fn held(&self, content: &[u8; 32], from: u32) -> io::Result<HeldShards> {
    self.provider.held(content, from)
  }

  fn head(&self, catalog: &[u8; 32]) -> io::Result<Option<Vec<u8>>> {
    self.provider.head(catalog)
  }

  fn merge_head(
    &self,
    catalog: &[u8; 32],
    existing: Option<&[u8]>,
    incoming: &[u8],
  ) -> io::Result<Option<Vec<u8>>> {
    self.provider.merge_head(catalog, existing, incoming)
  }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_holder_fetches_as_many_shards_at_once_as_it_may() -> TestResult {
  let several = first_round(4, 1 << 30).await?;
  assert_eq!((several.fetched, several.used), (FILES, FILES * LEN));
  assert!((2..=4).contains(&several.at_once), "{}", several.at_once);
  let single = first_round(1, 1 << 30).await?;
  assert_eq!((single.fetched, single.at_once), (FILES, 1));
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn shards_fetched_at_once_stay_within_the_quota() -> TestResult {
  let round = first_round(8, 10 * LEN + LEN / 2).await?;
  assert_eq!((round.fetched, round.over_quota), (10, FILES - 10));
  assert_eq!(round.used, 10 * LEN);
  Ok(())
}

/// What the first round of a new holder did.
struct FirstRound {
  fetched: usize,
  over_quota: usize,
  /// Bytes of the shards it keeps.
  used: usize,
  /// Most shards it asked for at a time.
  at_once: usize,
}

/// A catalog that only a [`Slow`] holder serves.
struct Library {
  work: tempfile::TempDir,
  catalog: CatalogId,
  files: Vec<(ContentId, Vec<u8>)>,
  slow: Network,
  /// Most shards asked for at a time.
  most: Arc<AtomicUsize>,
}

/// Publishes files of `lengths` with `coding`, and leaves them with a slow
/// holder.
async fn library(
  coding: CodingParams,
  lengths: &[usize],
  fails_once: bool,
) -> Result<Library, Box<dyn Error>> {
  let work = tempfile::tempdir()?;
  let publisher = Node::start(&work.path().join("publisher"), NodeConfig::parse(NETWORK)?).await?;
  let catalog = publisher.publisher().create_catalog(
    "Thư viện",
    "takedown@example.org",
    PublisherParams {
      coding: Some(coding),
      create_torrent: Some(false),
      ..PublisherParams::default()
    },
    &work.path().join("recovery.key"),
  )?;
  let slow_folder = work.path().join("slow");
  let store = Arc::new(Store::open(&slow_folder)?);
  let mut files = Vec::new();
  for (n, len) in lengths.iter().enumerate() {
    let name = format!("{n}.bin");
    let file = work.path().join(&name);
    let mut noise = vec![0; *len];
    let mut xof = blake3::Hasher::new()
      .update(&n.to_le_bytes())
      .finalize_xof();
    xof.fill(&mut noise);
    std::fs::write(&file, &noise)?;
    let content = publisher.publisher().publish_file(
      catalog,
      &file,
      FileInfo {
        path: name.clone(),
        title: name.clone(),
        media_type: None,
        license: License::Spdx("CC0-1.0".into()),
        attribution: None,
        sources: vec![],
      },
    )?;
    let layout = publisher.store().layout(content)?.ok_or("no layout")?;
    store.put_layout(&layout)?;
    store.pin_whole_file(Owner(catalog.0), content, &file, name.as_ref())?;
    files.push((content, noise));
  }
  publisher.upkeep().await?;
  let seed = publisher.network().invite()?;

  let catalogs = Catalogs::open(&slow_folder)?;
  let config = NetConfig {
    secret_key: [90; 32],
    address: AddressMode::Public,
    relays: vec![],
    bind: Some(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))),
    pow_nonce: None,
    dht_per_range: 20,
    local_addresses: true,
    seeds: vec![seed],
    proxy: None,
    serve: Default::default(),
  };
  let most = Arc::new(AtomicUsize::new(0));
  let slow = Network::bind(
    &config,
    Arc::new(Slow {
      provider: NodeProvider::new(catalogs.clone(), Some(store)),
      fails_once,
      failed: Mutex::default(),
      now: AtomicUsize::new(0),
      most: Arc::clone(&most),
    }),
  )
  .await?;
  slow.join(&[], &config.seed_records().await?).await;
  sync_catalog(&slow, &catalogs, catalog).await?;
  publish_catalog(&slow, &catalogs, catalog, 1 << 30, &Location::default()).await?;
  publisher.shutdown().await?;
  Ok(Library {
    work,
    catalog,
    files,
    slow,
    most,
  })
}

/// Runs a new holder with these options against a slow one.
async fn first_round(transfers: usize, quota: usize) -> Result<FirstRound, Box<dyn Error>> {
  // Two holders and two shards, so each holder has one of every file.
  let library = library(CodingParams::new(1, 1)?, &[LEN; FILES], false).await?;
  let (catalog, invite) = (library.catalog, library.slow.invite()?);
  let node = Node::start(
    &library.work.path().join("holder"),
    NodeConfig::parse(&format!(
      "{NETWORK}seeds = [\"{invite}\"]\n\n[storage]\nquota = {quota}\n\n[healing]\ntransfers = {transfers}\n\n[catalog.\"{catalog}\"]\n"
    ))?,
  )
  .await?;
  let report = node.upkeep().await?;
  let (_, replication) = report.replicated.first().ok_or("nothing replicated")?;
  let mut used = 0;
  for content in node.store().owned_by(Owner(catalog.0))? {
    for id in node.store().shards_of(content)? {
      used += node.store().get_shard(id)?.ok_or("a shard is gone")?.len();
    }
  }
  node.shutdown().await?;
  library.slow.shutdown().await?;
  Ok(FirstRound {
    fetched: replication.fetched,
    over_quota: replication.over_quota,
    used,
    at_once: library.most.load(Ordering::SeqCst),
  })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reader_fetches_groups_side_by_side_and_asks_again() -> TestResult {
  // Three groups of four data shards, each of which fails once.
  let coding = CodingParams::new(4, 4)?;
  let library = library(coding, &[(9 << 20) + 3], true).await?;
  let (content, bytes) = library.files.first().ok_or("no file")?;
  let reader = Node::start(
    &library.work.path().join("reader"),
    NodeConfig::parse(&format!(
      "{NETWORK}seeds = [\"{}\"]\n\n[catalog.\"{}\"]\nstorage.quota = 0\n",
      library.slow.invite()?,
      library.catalog
    ))?,
  )
  .await?;
  reader.upkeep().await?;
  let out = library.work.path().join("read.bin");
  let report = reader.read(*content, &out).await?;
  assert!(std::fs::read(&out)? == *bytes, "the read differs");
  assert_eq!(report.from_holders, 12);
  let at_once = library.most.load(Ordering::SeqCst);
  assert!(at_once > 4, "one group at a time: {at_once}");
  reader.shutdown().await?;
  library.slow.shutdown().await?;
  Ok(())
}
