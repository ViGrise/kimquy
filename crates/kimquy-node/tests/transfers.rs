//! A holder fetches the shards of several groups side by side, as many as
//! `healing.transfers` says, and stays within its quota as it does.

use std::error::Error;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use kimquy_catalog::{License, PublisherParams};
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
    let shard = self.provider.shard(id);
    self.now.fetch_sub(1, Ordering::SeqCst);
    shard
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

/// Runs a new holder with these options against one that takes a while over
/// each shard.
async fn first_round(transfers: usize, quota: usize) -> Result<FirstRound, Box<dyn Error>> {
  let work = tempfile::tempdir()?;
  let publisher = Node::start(&work.path().join("publisher"), NodeConfig::parse(NETWORK)?).await?;
  let catalog = publisher.publisher().create_catalog(
    "Thư viện",
    "takedown@example.org",
    PublisherParams {
      // Two holders and two shards, so each holder has one of every file.
      coding: Some(CodingParams::new(1, 1)?),
      create_torrent: Some(false),
      ..PublisherParams::default()
    },
    &work.path().join("recovery.key"),
  )?;
  let slow_folder = work.path().join("slow");
  let store = Arc::new(Store::open(&slow_folder)?);
  for n in 0..FILES {
    let name = format!("{n}.bin");
    let file = work.path().join(&name);
    let mut noise = vec![0; LEN];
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
    seeds: vec![seed],
    proxy: None,
    serve: Default::default(),
  };
  let most = Arc::new(AtomicUsize::new(0));
  let slow = Network::bind(
    &config,
    Arc::new(Slow {
      provider: NodeProvider::new(catalogs.clone(), Some(store)),
      now: AtomicUsize::new(0),
      most: Arc::clone(&most),
    }),
  )
  .await?;
  slow.join(&[], &config.seed_records().await?).await;
  sync_catalog(&slow, &catalogs, catalog).await?;
  publish_catalog(&slow, &catalogs, catalog, 1 << 30, &Location::default()).await?;
  let invite = slow.invite()?;
  publisher.shutdown().await?;

  let node = Node::start(
    &work.path().join("holder"),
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
  slow.shutdown().await?;
  Ok(FirstRound {
    fetched: replication.fetched,
    over_quota: replication.over_quota,
    used,
    at_once: most.load(Ordering::SeqCst),
  })
}
