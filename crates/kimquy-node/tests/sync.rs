//! A catalog published on one node reaches a subscriber on another through
//! the DHT and the fetch protocol.

use std::error::Error;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

mod common;

use common::{Publisher, record, view};
use kimquy_catalog::{RemovalReason, Tombstone};
use kimquy_erasure::ShardId;
use kimquy_net::{AddressMode, NetConfig, Network, Provider};
use kimquy_node::locate::Location;
use kimquy_node::{Catalogs, NodeProvider, publish_catalog, sync_catalog};

type TestResult = Result<(), Box<dyn Error>>;

fn net_config(n: u8) -> NetConfig {
  NetConfig {
    secret_key: [n + 1; 32],
    address: AddressMode::Public,
    relays: vec![],
    bind: Some(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))),
    pow_nonce: None,
    dht_per_range: 20,
    local_addresses: true,
    seeds: vec![],
    proxy: None,
    serve: Default::default(),
  }
}

/// Serves what a node would, except for tree nodes while `withholds` is set.
struct Withholding {
  provider: NodeProvider,
  withholds: AtomicBool,
}

impl Provider for Withholding {
  fn object(&self, hash: &[u8; 32]) -> io::Result<Option<Vec<u8>>> {
    if self.withholds.load(Ordering::Relaxed) {
      return Ok(None);
    }
    self.provider.object(hash)
  }

  fn shard(&self, id: ShardId) -> io::Result<Option<Vec<u8>>> {
    self.provider.shard(id)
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
async fn a_subscriber_syncs_a_catalog_and_then_only_its_changes() -> TestResult {
  let folders = (0..10)
    .map(|_| tempfile::tempdir())
    .collect::<Result<Vec<_>, _>>()?;
  let mut nodes = Vec::new();
  let mut catalogs = Vec::new();
  for (n, folder) in folders.iter().enumerate() {
    let node_catalogs = Catalogs::open(folder.path())?;
    let config = net_config(n as u8);
    nodes.push(
      Network::bind(
        &config,
        Arc::new(NodeProvider::new(node_catalogs.clone(), None)),
      )
      .await?,
    );
    catalogs.push(node_catalogs);
  }
  let seed = nodes[0].addr();
  for node in &nodes[1..] {
    node.dht().bootstrap(std::slice::from_ref(&seed)).await;
  }
  for node in &nodes {
    node.dht().bootstrap(&[]).await;
  }

  let (publisher, subscriber) = (1, 8);
  let mut catalog = Publisher::new()?;
  for n in 0..300 {
    catalog.branch.add(record(n, 100))?;
  }
  catalog.commit(&catalogs[publisher], 1)?;
  publish_catalog(
    &nodes[publisher],
    &catalogs[publisher],
    catalog.id,
    1 << 30,
    &Location::default(),
  )
  .await?;

  let first = sync_catalog(&nodes[subscriber], &catalogs[subscriber], catalog.id).await?;
  assert_eq!(first.header_seq, 1);
  assert_eq!(first.holders, 1);
  assert!(first.nodes_fetched > 2);
  assert_eq!(
    view(&catalogs[subscriber], &catalog.id)?,
    view(&catalogs[publisher], &catalog.id)?
  );

  catalog.branch.add(record(300, 200))?;
  catalog.branch.remove(Tombstone {
    key: record(7, 100).content_id.0,
    reason: RemovalReason::Error,
    note: None,
    time: 200,
    extensions: vec![],
  })?;
  catalog.commit(&catalogs[publisher], 2)?;
  publish_catalog(
    &nodes[publisher],
    &catalogs[publisher],
    catalog.id,
    1 << 30,
    &Location::default(),
  )
  .await?;

  let second = sync_catalog(&nodes[subscriber], &catalogs[subscriber], catalog.id).await?;
  assert_eq!(second.header_seq, 2);
  assert!(
    second.nodes_fetched < first.nodes_fetched / 2,
    "fetched {} nodes for two changes",
    second.nodes_fetched
  );
  let synced = view(&catalogs[subscriber], &catalog.id)?;
  assert_eq!(synced, view(&catalogs[publisher], &catalog.id)?);
  assert_eq!(synced.len(), 300);

  // A node that only stores the DHT value knows the head without holding the catalog.
  let stranger = 4;
  assert!(catalogs[stranger].head(&catalog.id)?.is_none());

  for node in nodes {
    node.shutdown().await?;
  }
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_head_whose_trees_cannot_be_fetched_is_not_kept() -> TestResult {
  let folders = (0..2)
    .map(|_| tempfile::tempdir())
    .collect::<Result<Vec<_>, _>>()?;
  let (publishing, subscribing) = (
    Catalogs::open(folders[0].path())?,
    Catalogs::open(folders[1].path())?,
  );
  let withholding = Arc::new(Withholding {
    provider: NodeProvider::new(publishing.clone(), None),
    withholds: AtomicBool::new(false),
  });
  let publisher = Network::bind(&net_config(0), withholding.clone()).await?;
  let subscriber = Network::bind(
    &net_config(1),
    Arc::new(NodeProvider::new(subscribing.clone(), None)),
  )
  .await?;
  subscriber
    .dht()
    .bootstrap(std::slice::from_ref(&publisher.addr()))
    .await;
  publisher.dht().bootstrap(&[]).await;

  let mut catalog = Publisher::new()?;
  for n in 0..50 {
    catalog.branch.add(record(n, 100))?;
  }
  catalog.commit(&publishing, 1)?;
  publish_catalog(
    &publisher,
    &publishing,
    catalog.id,
    1 << 30,
    &Location::default(),
  )
  .await?;
  sync_catalog(&subscriber, &subscribing, catalog.id).await?;
  let first = view(&subscribing, &catalog.id)?;

  // The next version's head arrives, but none of its new tree nodes do.
  catalog.branch.add(record(50, 200))?;
  catalog.commit(&publishing, 2)?;
  publish_catalog(
    &publisher,
    &publishing,
    catalog.id,
    1 << 30,
    &Location::default(),
  )
  .await?;
  withholding.withholds.store(true, Ordering::Relaxed);
  assert!(
    sync_catalog(&subscriber, &subscribing, catalog.id)
      .await
      .is_err()
  );
  assert_eq!(
    view(&subscribing, &catalog.id)?,
    first,
    "the catalog still reads whole"
  );

  withholding.withholds.store(false, Ordering::Relaxed);
  assert_eq!(
    sync_catalog(&subscriber, &subscribing, catalog.id)
      .await?
      .header_seq,
    2
  );
  assert_eq!(
    view(&subscribing, &catalog.id)?,
    view(&publishing, &catalog.id)?
  );

  publisher.shutdown().await?;
  subscriber.shutdown().await?;
  Ok(())
}
