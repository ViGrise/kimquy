//! Fetching between two local nodes, directly and through a relay.

use std::collections::HashMap;
use std::error::Error;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use iroh::tls::CaTlsConfig;
use kimquy_content::ContentId;
use kimquy_content::proof::verify_chunk;
use kimquy_erasure::{HeldShards, ShardId};
use kimquy_net::audit::{Answer, Challenge};
use kimquy_net::dht::AddressRecord;
use kimquy_net::{
  AddressMode, DEFAULT_DHT_PER_RANGE, FETCH_ALPN, NetConfig, NetError, Network, OBJECT_PART,
  Provider, Route,
};
use rustls::NamedGroup;
use rustls::crypto::CryptoProvider;

type TestResult = Result<(), Box<dyn Error>>;

/// Serves fixed objects, shards and heads; `lie` serves wrong bytes for
/// every object and one changed byte in every shard.
#[derive(Default)]
struct Fixed {
  objects: HashMap<[u8; 32], Vec<u8>>,
  shards: HashMap<ShardId, Vec<u8>>,
  heads: HashMap<[u8; 32], Vec<u8>>,
  lie: bool,
  /// The peer served as an audited holder.
  audited: Option<[u8; 32]>,
}

impl Provider for Fixed {
  fn audited_holder(&self, peer: &[u8; 32]) -> bool {
    self.audited.as_ref() == Some(peer)
  }

  fn object(&self, hash: &[u8; 32]) -> io::Result<Option<Vec<u8>>> {
    Ok(self.objects.get(hash).map(|b| {
      if self.lie {
        b"forged".to_vec()
      } else {
        b.clone()
      }
    }))
  }

  fn shard(&self, id: ShardId) -> io::Result<Option<Vec<u8>>> {
    Ok(self.shards.get(&id).map(|b| {
      let mut b = b.clone();
      if self.lie {
        b[0] ^= 1;
      }
      b
    }))
  }

  fn held(&self, content: &[u8; 32], from: u32) -> io::Result<HeldShards> {
    let shards = self.shards.keys();
    let mut held: Vec<_> = shards
      .filter(|id| &id.content_id.0 == content && id.group >= from)
      .map(|id| (id.group, id.index))
      .collect();
    held.sort_unstable();
    Ok(HeldShards::from_sorted(held))
  }

  fn merge_head(
    &self,
    _catalog: &[u8; 32],
    _existing: Option<&[u8]>,
    _incoming: &[u8],
  ) -> io::Result<Option<Vec<u8>>> {
    Ok(None)
  }

  fn head(&self, catalog: &[u8; 32]) -> io::Result<Option<Vec<u8>>> {
    if catalog == &[0xee; 32] {
      return Err(io::Error::other("/secret/path/heads is unreadable"));
    }
    Ok(self.heads.get(catalog).cloned())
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

const AUDITED: ShardId = ShardId {
  content_id: ContentId([9; 32]),
  group: 0,
  index: 12,
};

fn audited_shard() -> Vec<u8> {
  (0..100_000u32).map(|n| (n % 251) as u8).collect()
}

fn provider(lie: bool) -> Arc<Fixed> {
  let object = b"a catalog tree node".to_vec();
  let shard = ShardId {
    content_id: ContentId([7; 32]),
    group: 2,
    index: 31,
  };
  Arc::new(Fixed {
    objects: HashMap::from([(*blake3::hash(&object).as_bytes(), object)]),
    shards: HashMap::from([(shard, vec![1, 2, 3, 4]), (AUDITED, audited_shard())]),
    heads: HashMap::from([([5; 32], b"heads".to_vec())]),
    lie,
    audited: None,
  })
}

#[tokio::test(flavor = "multi_thread")]
async fn readers_are_served_at_the_peer_rate_and_audited_holders_are_not() -> TestResult {
  let big = vec![7; 400_000];
  let hash = *blake3::hash(&big).as_bytes();
  let holder_key = [12; 32];
  let mut serving = config(10, AddressMode::Public, vec![]);
  serving.serve.peer_rate = 500_000;
  let server = Network::bind(
    &serving,
    Arc::new(Fixed {
      objects: HashMap::from([(hash, big)]),
      audited: Some(*iroh::SecretKey::from_bytes(&holder_key).public().as_bytes()),
      ..Fixed::default()
    }),
  )
  .await?;
  // Two objects of 400 kB at 500 kB/s: the second waits about 0.8 s.
  let timed = |seed: [u8; 32]| {
    let server_addr = server.addr();
    async move {
      let mut client_config = config(0, AddressMode::Public, vec![]);
      client_config.secret_key = seed;
      let client = Network::bind(&client_config, Arc::new(Fixed::default())).await?;
      let peer = client.connect(server_addr).await?;
      let start = std::time::Instant::now();
      for _ in 0..2 {
        peer.object(&hash).await?.ok_or("no object")?;
      }
      let elapsed = start.elapsed();
      client.shutdown().await?;
      Ok::<_, Box<dyn Error>>(elapsed)
    }
  };
  let reader = timed([11; 32]).await?;
  assert!(
    reader >= std::time::Duration::from_millis(700),
    "{reader:?}"
  );
  let holder = timed(holder_key).await?;
  assert!(holder < std::time::Duration::from_millis(500), "{holder:?}");
  server.shutdown().await?;
  Ok(())
}

#[tokio::test]
async fn a_large_object_arrives_whole_in_parts() -> TestResult {
  let mut fixed = Fixed::default();
  let mut hashes = Vec::new();
  for len in [2 * OBJECT_PART, 2 * OBJECT_PART + 77] {
    let bytes: Vec<u8> = (0..len).map(|n| (n % 251) as u8).collect();
    let hash = *blake3::hash(&bytes).as_bytes();
    hashes.push((hash, bytes.clone()));
    fixed.objects.insert(hash, bytes);
  }
  let server = Network::bind(&config(1, AddressMode::Public, vec![]), Arc::new(fixed)).await?;
  let client = Network::bind(
    &config(3, AddressMode::Public, vec![]),
    Arc::new(Fixed::default()),
  )
  .await?;
  let peer = client.connect(server.addr()).await?;
  for (hash, bytes) in hashes {
    assert!(peer.object(&hash).await? == Some(bytes), "wrong bytes");
    let most = 2 * OBJECT_PART as u64 - 1;
    let limited = peer.object_within(&hash, most, None).await;
    assert!(matches!(limited, Err(NetError::Protocol(_))));
  }
  for node in [server, client] {
    node.shutdown().await?;
  }
  Ok(())
}

#[tokio::test]
async fn a_node_fetches_what_a_peer_holds_and_checks_objects() -> TestResult {
  let server = Network::bind(&config(1, AddressMode::Public, vec![]), provider(false)).await?;
  let liar = Network::bind(&config(2, AddressMode::Public, vec![]), provider(true)).await?;
  let client = Network::bind(
    &config(3, AddressMode::Public, vec![]),
    Arc::new(Fixed::default()),
  )
  .await?;

  let peer = client.connect(server.addr()).await?;
  assert_eq!(peer.public_key(), server.public_key());

  let hash = *blake3::hash(b"a catalog tree node").as_bytes();
  assert_eq!(
    peer.object(&hash).await?,
    Some(b"a catalog tree node".to_vec())
  );
  assert_eq!(peer.object(&[0; 32]).await?, None);
  let shard = ShardId {
    content_id: ContentId([7; 32]),
    group: 2,
    index: 31,
  };
  assert_eq!(peer.shard(shard).await?, Some(vec![1, 2, 3, 4]));
  let patience = Duration::from_secs(5);
  let held = peer.held(&[7; 32], patience).await?;
  assert_eq!(held, HeldShards::from_sorted([(2, 31)]));
  assert!(peer.held(&[8; 32], patience).await?.is_empty());
  assert_eq!(peer.head(&[5; 32]).await?, Some(b"heads".to_vec()));

  // A provider failure reaches the peer without its local details.
  match peer.head(&[0xee; 32]).await {
    Err(NetError::Remote(message)) => assert!(!message.contains("secret"), "{message}"),
    other => return Err(format!("expected a remote error, got {other:?}").into()),
  }

  let lying_peer = client.connect(liar.addr()).await?;
  assert!(matches!(
    lying_peer.object(&hash).await,
    Err(NetError::HashMismatch)
  ));

  for node in [server, liar, client] {
    node.shutdown().await?;
  }
  Ok(())
}

/// The groups two nodes agree on are the ones a node offers and accepts, so a
/// peer that knows the post-quantum hybrid alone tests both directions.
#[tokio::test]
async fn nodes_connect_with_the_post_quantum_key_exchange_alone() -> TestResult {
  let node = Network::bind(&config(1, AddressMode::Public, vec![]), provider(false)).await?;
  let mut hybrid: CryptoProvider = (*iroh::tls::default_provider()).clone();
  hybrid
    .kx_groups
    .retain(|group| group.name() == NamedGroup::X25519MLKEM768);
  let peer = config(2, AddressMode::Public, vec![])
    .endpoint_builder()?
    .crypto_provider(Arc::new(hybrid))
    .alpns(vec![FETCH_ALPN.to_vec()])
    .bind()
    .await?;

  peer.connect(node.addr(), FETCH_ALPN).await?;

  let accepting = peer.clone();
  let accepted = tokio::spawn(async move {
    match accepting.accept().await {
      Some(incoming) => incoming.await.map_err(|e| e.to_string()),
      None => Err("the endpoint closed".into()),
    }
  });
  let _to_peer = node.connect(peer.addr()).await?;
  accepted.await??;

  peer.close().await;
  node.shutdown().await?;
  Ok(())
}

#[tokio::test]
async fn a_holder_proves_chunks_of_the_shard_it_keeps() -> TestResult {
  let holder = Network::bind(&config(4, AddressMode::Public, vec![]), provider(false)).await?;
  let liar = Network::bind(&config(5, AddressMode::Public, vec![]), provider(true)).await?;
  let auditor = Network::bind(
    &config(6, AddressMode::Public, vec![]),
    Arc::new(Fixed::default()),
  )
  .await?;
  let hash = *blake3::hash(&audited_shard()).as_bytes();
  let challenge = Challenge {
    shard: AUDITED,
    chunks: vec![0, 41, 97],
    nonce: [3; 16],
  };
  let proves = |answer: &Answer| {
    answer.proofs.len() == 3
      && challenge
        .chunks
        .iter()
        .zip(&answer.proofs)
        .all(|(&chunk, proof)| verify_chunk(&hash, chunk, proof).is_some())
  };

  let answer = auditor
    .audit(holder.addr(), &challenge)
    .await?
    .ok_or("no shard")?;
  assert!(proves(&answer));
  let forged = auditor
    .audit(liar.addr(), &challenge)
    .await?
    .ok_or("no shard")?;
  assert!(!proves(&forged), "a changed shard fails the audit");
  let missing = Challenge {
    shard: ShardId {
      index: 13,
      ..AUDITED
    },
    ..challenge.clone()
  };
  assert_eq!(auditor.audit(holder.addr(), &missing).await?, None);
  let past_the_end = Challenge {
    chunks: vec![98],
    ..challenge.clone()
  };
  assert!(auditor.audit(holder.addr(), &past_the_end).await.is_err());

  for node in [holder, liar, auditor] {
    node.shutdown().await?;
  }
  Ok(())
}

#[tokio::test]
async fn nodes_on_one_local_network_meet_through_a_relay_and_connect_directly() -> TestResult {
  let (_relay_map, relay_url, _relay) = iroh::test_utils::run_relay_server().await?;
  let bind = async |seed| -> Result<Network, NetError> {
    let mut cfg = config(seed, AddressMode::Public, vec![relay_url.to_string()]);
    cfg.local_addresses = false;
    let builder = cfg
      .endpoint_builder()?
      .ca_tls_config(CaTlsConfig::insecure_skip_verify());
    Network::bind_with(&cfg, builder, provider(false)).await
  };
  let (server, client) = (bind(41).await?, bind(42).await?);
  assert!(server.addr().ip_addrs().next().is_some());
  tokio::time::timeout(Duration::from_secs(20), server.online()).await?;
  let record = server.dht().own_record().ok_or("no record")?;
  assert_eq!(record.addrs, vec![], "strangers learn no local address");
  assert_eq!(record.relay, Some(relay_url.to_string()));

  let peer = client.connect(record.endpoint_addr()?).await?;
  let direct = async {
    while !matches!(peer.route(), Some(Route::Direct(_))) {
      tokio::time::sleep(Duration::from_millis(50)).await;
    }
  };
  tokio::time::timeout(Duration::from_secs(20), direct).await?;
  client.shutdown().await?;
  server.shutdown().await?;
  Ok(())
}

#[tokio::test]
async fn an_invite_works_after_its_node_moved_to_another_relay() -> TestResult {
  let (_first_map, first, _first) = iroh::test_utils::run_relay_server().await?;
  let (_second_map, second, _second) = iroh::test_utils::run_relay_server().await?;
  let bind = async |seed, relays: &[&iroh::RelayUrl]| -> Result<Network, NetError> {
    let relays = relays.iter().map(|url| url.to_string()).collect();
    let cfg = config(seed, AddressMode::RelayOnly, relays);
    let builder = cfg
      .endpoint_builder()?
      .ca_tls_config(CaTlsConfig::insecure_skip_verify());
    Network::bind_with(&cfg, builder, provider(false)).await
  };
  let moved = bind(51, &[&second]).await?;
  tokio::time::timeout(Duration::from_secs(20), moved.online()).await?;
  let current = moved.dht().own_record().ok_or("no record")?;
  // The invite is from the time when the node's home was the first relay.
  let old = AddressRecord::sign(
    moved.endpoint().secret_key(),
    current.nonce,
    Some(first.to_string()),
    vec![],
    current.time,
  )?;
  let joining = bind(52, &[&first, &second]).await?;
  assert_eq!(joining.join(&[], &[old]).await, 1);
  let peer = joining.connect(moved.endpoint().id()).await?;
  assert_eq!(peer.head(&[5; 32]).await?, Some(b"heads".to_vec()));
  joining.shutdown().await?;
  moved.shutdown().await?;
  Ok(())
}

#[tokio::test]
async fn a_relay_only_node_serves_without_revealing_its_address() -> TestResult {
  let (_relay_map, relay_url, _relay) = iroh::test_utils::run_relay_server().await?;
  let relays = vec![relay_url.to_string()];
  let trust_test_relay = |cfg: &NetConfig| -> Result<_, NetError> {
    Ok(
      cfg
        .endpoint_builder()?
        .ca_tls_config(CaTlsConfig::insecure_skip_verify()),
    )
  };

  let mut hidden_cfg = config(1, AddressMode::RelayOnly, relays.clone());
  hidden_cfg.local_addresses = false;
  let hidden =
    Network::bind_with(&hidden_cfg, trust_test_relay(&hidden_cfg)?, provider(false)).await?;
  let client_cfg = config(2, AddressMode::Public, relays);
  let client = Network::bind_with(
    &client_cfg,
    trust_test_relay(&client_cfg)?,
    Arc::new(Fixed::default()),
  )
  .await?;
  if hidden.addr().relay_urls().next().is_none() {
    assert!(
      hidden.invite().is_err(),
      "nobody can call a node without its relay"
    );
  }
  tokio::time::timeout(std::time::Duration::from_secs(20), hidden.online()).await?;

  assert!(
    hidden.endpoint().bound_sockets().is_empty(),
    "a relay-only node holds no UDP socket"
  );
  let addr = hidden.addr();
  assert_eq!(
    addr.ip_addrs().count(),
    0,
    "a relay-only node announces no IP address"
  );
  assert_eq!(addr.relay_urls().count(), 1);

  let peer = client.connect(addr).await?;
  let hash = *blake3::hash(b"a catalog tree node").as_bytes();
  assert_eq!(
    peer.object(&hash).await?,
    Some(b"a catalog tree node".to_vec())
  );
  // Give hole punching time to try, then check that every path goes through the relay.
  tokio::time::sleep(std::time::Duration::from_secs(2)).await;
  let paths = peer.connection().paths();
  assert!(
    paths.iter().all(|path| path.is_relay()),
    "a direct path to a relay-only node opened"
  );

  hidden.shutdown().await?;
  client.shutdown().await?;
  Ok(())
}

#[test]
fn relay_only_without_relays_is_refused_when_the_configuration_loads() {
  let cfg = NetConfig {
    secret_key: [1; 32],
    address: AddressMode::RelayOnly,
    relays: vec![],
    bind: None,
    pow_nonce: None,
    dht_per_range: DEFAULT_DHT_PER_RANGE,
    local_addresses: true,
    seeds: vec![],
    proxy: None,
    serve: Default::default(),
  };
  assert!(matches!(cfg.validate(), Err(NetError::Config(_))));
}

#[tokio::test]
async fn a_reader_works_for_its_place_at_a_busy_holder_only() -> TestResult {
  let big = vec![7; 2_000_000];
  let hash = *blake3::hash(&big).as_bytes();
  let mut serving = config(20, AddressMode::Public, vec![]);
  serving.serve.reader_rate = 400_000;
  serving.serve.work_bits = 4;
  let server = Network::bind(
    &serving,
    Arc::new(Fixed {
      objects: HashMap::from([(hash, big)]),
      ..Fixed::default()
    }),
  )
  .await?;
  let reader = Network::bind(
    &config(21, AddressMode::Public, vec![]),
    Arc::new(Fixed::default()),
  )
  .await?;
  assert!(!reader.work_for(server.addr()).await?, "no reader queues");
  // The first object takes five seconds of the readers' rate.
  let peer = reader.connect(server.addr()).await?;
  assert!(peer.object(&hash).await?.is_some());
  assert!(reader.work_for(server.addr()).await?);
  assert!(
    !reader.work_for(server.addr()).await?,
    "its work still pays for its place"
  );

  serving.serve.reader_rate = 0;
  assert!(matches!(serving.validate(), Err(NetError::Config(_))));
  reader.shutdown().await?;
  server.shutdown().await?;
  Ok(())
}

#[tokio::test]
async fn a_peer_that_keeps_sending_malformed_messages_is_turned_away() -> TestResult {
  let mut serving = config(30, AddressMode::Public, vec![]);
  serving.serve.ban_time = 600;
  let server = Network::bind(&serving, provider(false)).await?;
  let hash = *blake3::hash(b"a catalog tree node").as_bytes();
  let bind = |seed| async move {
    let config = config(seed, AddressMode::Public, vec![]);
    Network::bind(&config, Arc::new(Fixed::default())).await
  };
  let (faulty, honest) = (bind(31).await?, bind(32).await?);

  let peer = faulty.connect(server.addr()).await?;
  for _ in 0..10 {
    assert!(peer.object(&hash).await?.is_some(), "not banned yet");
    let (mut send, mut recv) = peer.connection().open_bi().await?;
    send.write_all(b"no request").await?;
    send.finish()?;
    recv.read_to_end(1024).await?;
  }
  assert!(
    peer.object(&hash).await.is_err(),
    "the open connection ends"
  );
  let again = async { faulty.connect(server.addr()).await?.object(&hash).await };
  assert!(again.await.is_err(), "and another one serves nothing");
  assert!(
    server
      .audit(
        honest.addr(),
        &Challenge {
          shard: AUDITED,
          chunks: vec![0],
          nonce: [1; 16],
        }
      )
      .await?
      .is_none(),
    "the node itself still calls others"
  );
  let peer = honest.connect(server.addr()).await?;
  assert!(peer.object(&hash).await?.is_some(), "others are served");
  for node in [faulty, honest, server] {
    node.shutdown().await?;
  }
  Ok(())
}

#[tokio::test]
async fn a_peer_over_the_request_limit_is_turned_away_unless_it_is_an_audited_holder() -> TestResult
{
  let holder_key = [35; 32];
  let mut serving = config(33, AddressMode::Public, vec![]);
  serving.serve.ban_time = 600;
  serving.serve.peer_requests = 20;
  let server = Network::bind(
    &serving,
    Arc::new(Fixed {
      audited: Some(*iroh::SecretKey::from_bytes(&holder_key).public().as_bytes()),
      ..Fixed::default()
    }),
  )
  .await?;
  for (seed, served) in [(34, false), (35, true)] {
    let config = config(seed, AddressMode::Public, vec![]);
    let client = Network::bind(&config, Arc::new(Fixed::default())).await?;
    let peer = client.connect(server.addr()).await?;
    for _ in 0..20 {
      peer.object(&[1; 32]).await?;
    }
    assert_eq!(peer.object(&[1; 32]).await.is_ok(), served);
    client.shutdown().await?;
  }
  server.shutdown().await?;

  serving.serve.ban_time = 0;
  assert!(matches!(serving.validate(), Err(NetError::Config(_))));
  Ok(())
}
