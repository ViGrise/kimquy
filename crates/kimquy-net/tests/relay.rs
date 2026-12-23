//! Two nodes reach each other through the relay that `kimquy relay` runs.

use std::collections::HashMap;
use std::error::Error;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::sync::Arc;
use std::time::Duration;

use kimquy_erasure::{HeldShards, ShardId};
use kimquy_net::relay::RelayServer;
use kimquy_net::{AddressMode, DEFAULT_DHT_PER_RANGE, NetConfig, Network, Provider};

type TestResult = Result<(), Box<dyn Error>>;

/// Serves fixed objects by hash.
#[derive(Default)]
struct Objects(HashMap<[u8; 32], Vec<u8>>);

impl Provider for Objects {
  fn object(&self, hash: &[u8; 32]) -> io::Result<Option<Vec<u8>>> {
    Ok(self.0.get(hash).cloned())
  }

  fn shard(&self, _id: ShardId) -> io::Result<Option<Vec<u8>>> {
    Ok(None)
  }

  fn held(&self, _content: &[u8; 32], _from: u32) -> io::Result<HeldShards> {
    Ok(HeldShards::default())
  }

  fn merge_head(
    &self,
    _catalog: &[u8; 32],
    _existing: Option<&[u8]>,
    _incoming: &[u8],
  ) -> io::Result<Option<Vec<u8>>> {
    Ok(None)
  }

  fn head(&self, _catalog: &[u8; 32]) -> io::Result<Option<Vec<u8>>> {
    Ok(None)
  }
}

fn config(seed: u8, address: AddressMode, relays: Vec<String>) -> NetConfig {
  let bind = (address == AddressMode::Public).then_some(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)));
  NetConfig {
    secret_key: [seed; 32],
    address,
    relays,
    bind,
    pow_nonce: None,
    dht_per_range: DEFAULT_DHT_PER_RANGE,
    local_addresses: true,
    seeds: vec![],
    proxy: None,
    serve: Default::default(),
  }
}

#[tokio::test]
async fn a_relay_only_node_is_reached_through_a_kimquy_relay() -> TestResult {
  // The relay's URL names its port, so the port is chosen before it starts.
  let listen = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?;
  let url = format!("http://{listen}");
  let relay = RelayServer::start(listen, std::slice::from_ref(&url)).await?;

  let object = b"a catalog tree node".to_vec();
  let hash = *blake3::hash(&object).as_bytes();
  let hidden = Network::bind(
    &config(1, AddressMode::RelayOnly, vec![url.clone()]),
    Arc::new(Objects(HashMap::from([(hash, object.clone())]))),
  )
  .await?;
  let client = Network::bind(
    &config(2, AddressMode::Public, vec![url]),
    Arc::new(Objects::default()),
  )
  .await?;
  tokio::time::timeout(Duration::from_secs(20), hidden.online()).await?;

  let peer = client.connect(hidden.addr()).await?;
  assert_eq!(peer.object(&hash).await?, Some(object));

  hidden.shutdown().await?;
  client.shutdown().await?;
  relay.stop().await?;
  Ok(())
}
