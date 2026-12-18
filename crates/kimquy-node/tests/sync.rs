//! A catalog published on one node reaches a subscriber on another through
//! the DHT and the fetch protocol.

use std::collections::BTreeMap;
use std::error::Error;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use kimquy_catalog::{
  Branch, CatalogHead, CatalogId, Genesis, Header, HeaderChain, License, MergedView, PublicKey,
  PublisherParams, Record, RemovalReason, Signer, SigningKey, Tombstone,
};
use kimquy_content::ContentId;
use kimquy_erasure::LayoutId;
use kimquy_net::{AddressMode, NetConfig, Network};
use kimquy_node::{Catalogs, NodeProvider, publish_catalog, sync_catalog};

type TestResult = Result<(), Box<dyn Error>>;

fn key(name: &str) -> SigningKey {
  SigningKey::from_bytes(blake3::hash(name.as_bytes()).as_bytes())
}

fn record(n: u32, time: u64) -> Record {
  Record {
    content_id: ContentId(*blake3::hash(&n.to_le_bytes()).as_bytes()),
    layout_id: LayoutId([1; 32]),
    size: 1000,
    media_type: "text/plain".into(),
    path: format!("texts/{n}.txt"),
    title: format!("Text {n}"),
    authors: vec![],
    date: None,
    language: None,
    description: None,
    identifiers: BTreeMap::new(),
    sources: vec![],
    license: License::Spdx("CC0-1.0".into()),
    attribution: None,
    replication: PublisherParams::default(),
    replaces: None,
    added: time,
    time,
    extensions: vec![],
  }
}

struct Publisher {
  genesis: Genesis,
  id: CatalogId,
  branch: Branch,
}

impl Publisher {
  fn new() -> Result<Self, Box<dyn Error>> {
    let genesis = Genesis {
      owner: PublicKey::of(&key("owner")),
      recovery_key_hash: PublicKey::of(&key("recovery")).hash(),
    };
    let id = genesis.id()?;
    Ok(Self {
      genesis,
      id,
      branch: Branch::new(),
    })
  }

  /// Signs header and branch version `seq` into `catalogs`.
  fn commit(&self, catalogs: &Catalogs, seq: u64) -> Result<(), Box<dyn Error>> {
    let mut header = Header::new(
      self.id,
      seq,
      1_800_000_000 + seq,
      "Open texts",
      "takedown@example.org",
    );
    header.signers = vec![Signer {
      key: PublicKey::of(&key("owner")),
      label: "main".into(),
    }];
    let header = header.sign(&key("owner"))?;
    let root = self.branch.commit(
      &mut catalogs.nodes(),
      &key("owner"),
      self.id,
      seq,
      1_800_000_000 + seq,
    )?;
    let verified = HeaderChain {
      genesis: self.genesis.clone(),
      headers: vec![header],
      resets: vec![],
    }
    .verify()?;
    catalogs.merge_head(&CatalogHead::new(&verified, self.genesis.clone(), [&root]))?;
    Ok(())
  }
}

fn view(catalogs: &Catalogs, id: &CatalogId) -> Result<MergedView, Box<dyn Error>> {
  let head = catalogs.head(id)?.ok_or("no head")?;
  let (_, roots) = head.verify()?;
  let branches = roots
    .iter()
    .map(|root| Ok((root.signer, Branch::load(&catalogs.nodes(), root)?)))
    .collect::<Result<Vec<_>, Box<dyn Error>>>()?;
  Ok(MergedView::new(
    branches.iter().map(|(signer, branch)| (*signer, branch)),
  ))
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
    let config = NetConfig {
      secret_key: [n as u8 + 1; 32],
      address: AddressMode::Public,
      relays: vec![],
      bind: Some(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))),
      pow_nonce: None,
      dht_per_range: 20,
      seeds: vec![],
    };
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
  publish_catalog(&nodes[publisher], &catalogs[publisher], catalog.id, 1 << 30).await?;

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
  publish_catalog(&nodes[publisher], &catalogs[publisher], catalog.id, 1 << 30).await?;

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
