//! A local DHT of twenty nodes: joining, holder records, address lookup and
//! catalog heads.

use std::error::Error;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use kimquy_erasure::ShardId;
use kimquy_net::dht::{HolderRecord, find_pow};
use kimquy_net::{AddressMode, NetConfig, Network, Provider};

type TestResult = Result<(), Box<dyn Error>>;

/// Keeps the larger of two heads, as a stand-in for the catalog layer, which
/// keeps the one with the newer verified header.
struct LargerHead;

impl Provider for LargerHead {
  fn object(&self, _: &[u8; 32]) -> io::Result<Option<Vec<u8>>> {
    Ok(None)
  }

  fn shard(&self, _: ShardId) -> io::Result<Option<Vec<u8>>> {
    Ok(None)
  }

  fn head(&self, _: &[u8; 32]) -> io::Result<Option<Vec<u8>>> {
    Ok(None)
  }

  fn merge_head(
    &self,
    _: &[u8; 32],
    existing: Option<&[u8]>,
    incoming: &[u8],
  ) -> io::Result<Option<Vec<u8>>> {
    if incoming.starts_with(b"forged") {
      return Ok(None);
    }
    Ok(Some(
      existing
        .filter(|e| *e > incoming)
        .unwrap_or(incoming)
        .to_vec(),
    ))
  }
}

fn config(seed: u8) -> NetConfig {
  let secret_key = [seed; 32];
  NetConfig {
    secret_key,
    address: AddressMode::Public,
    relays: vec![],
    bind: Some(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))),
    pow_nonce: Some(find_pow(
      iroh::SecretKey::from_bytes(&secret_key).public().as_bytes(),
    )),
    // Every node is on 127.0.0.1, one /24 range.
    dht_per_range: 20,
    local_addresses: true,
    seeds: vec![],
    proxy: None,
    serve: Default::default(),
  }
}

async fn network(count: u8) -> Result<Vec<Network>, Box<dyn Error>> {
  let mut nodes = Vec::new();
  for seed in 1..=count {
    nodes.push(Network::bind(&config(seed), Arc::new(LargerHead)).await?);
  }
  let seed = nodes[0].addr();
  for node in &nodes[1..] {
    assert_eq!(node.dht().bootstrap(std::slice::from_ref(&seed)).await, 1);
  }
  // Early joiners learn the later ones.
  for node in &nodes {
    node.dht().bootstrap(&[]).await;
  }
  Ok(nodes)
}

#[tokio::test(flavor = "multi_thread")]
async fn holders_are_found_from_any_node() -> TestResult {
  let nodes = network(20).await?;
  for node in &nodes {
    assert!(
      node.dht().contacts() >= 10,
      "a node knows only {} contacts",
      node.dht().contacts()
    );
  }

  let catalog = [0xca; 32];
  for holder in &nodes[3..6] {
    assert!(
      holder
        .dht()
        .announce_holder(catalog, 1 << 30, Some("VN".into()), None)
        .await?
        > 0
    );
  }
  let holders: Vec<HolderRecord> = nodes[17].dht().holders(catalog).await;
  let mut found: Vec<[u8; 32]> = holders.iter().map(|h| h.public_key).collect();
  found.sort();
  let mut expected: Vec<[u8; 32]> = nodes[3..6].iter().map(|n| n.public_key()).collect();
  expected.sort();
  assert_eq!(found, expected);
  assert!(holders.iter().all(|h| h.country.as_deref() == Some("VN")));

  // A node announcing again replaces its record instead of adding one.
  nodes[3]
    .dht()
    .announce_holder(catalog, 2 << 30, None, None)
    .await?;
  let holders = nodes[12].dht().holders(catalog).await;
  assert_eq!(holders.len(), 3);

  for node in nodes {
    node.shutdown().await?;
  }
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn addresses_and_heads_resolve_through_the_dht() -> TestResult {
  let nodes = network(20).await?;

  nodes[8].dht().publish_address().await?;
  let addr = nodes[15]
    .dht()
    .resolve(&nodes[8].public_key())
    .await
    .ok_or("not resolved")?;
  let peer = nodes[15].connect(addr).await?;
  assert_eq!(peer.public_key(), nodes[8].public_key());

  // Iroh resolves a bare public key through the DHT.
  let key = iroh::PublicKey::from_bytes(&nodes[13].public_key())?;
  nodes[13].dht().publish_address().await?;
  let peer = nodes[6].connect(key).await?;
  assert_eq!(peer.public_key(), nodes[13].public_key());

  let catalog = [0x4e; 32];
  nodes[2]
    .dht()
    .publish_head(catalog, b"head version 1".to_vec())
    .await?;
  nodes[9]
    .dht()
    .publish_head(catalog, b"head version 2".to_vec())
    .await?;
  assert_eq!(
    nodes[19].dht().head(catalog).await?,
    Some(b"head version 2".to_vec())
  );

  // Nodes keep what the provider refuses out of their stores.
  assert_eq!(
    nodes[4]
      .dht()
      .publish_head(catalog, b"forged head".to_vec())
      .await?,
    0
  );
  assert_eq!(
    nodes[11].dht().head(catalog).await?,
    Some(b"head version 2".to_vec())
  );

  for node in nodes {
    node.shutdown().await?;
  }
  Ok(())
}
