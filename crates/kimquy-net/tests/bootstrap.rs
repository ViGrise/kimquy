//! Joining through an invite, and again later through the peer cache.

use std::error::Error;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use kimquy_erasure::ShardId;
use kimquy_net::bootstrap::{
  PUBLIC_RELAYS, PUBLIC_SEEDS, Seed, invites_in_txt, load_peers, parse_invite, parse_seed,
  save_peers,
};
use kimquy_net::{AddressMode, NetConfig, Network, Provider};

type TestResult = Result<(), Box<dyn Error>>;

struct Nothing;

impl Provider for Nothing {
  fn object(&self, _: &[u8; 32]) -> io::Result<Option<Vec<u8>>> {
    Ok(None)
  }
  fn shard(&self, _: ShardId) -> io::Result<Option<Vec<u8>>> {
    Ok(None)
  }
  fn head(&self, _: &[u8; 32]) -> io::Result<Option<Vec<u8>>> {
    Ok(None)
  }
  fn merge_head(&self, _: &[u8; 32], _: Option<&[u8]>, _: &[u8]) -> io::Result<Option<Vec<u8>>> {
    Ok(None)
  }
}

async fn node(seed: u8) -> Result<Network, Box<dyn Error>> {
  let config = NetConfig {
    secret_key: [seed; 32],
    address: AddressMode::Public,
    relays: vec![],
    bind: Some(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))),
    pow_nonce: None,
    dht_per_range: 20,
    local_addresses: true,
    seeds: vec![],
    proxy: None,
    serve: Default::default(),
  };
  Ok(Network::bind(&config, Arc::new(Nothing)).await?)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_node_joins_by_invite_and_rejoins_from_its_cache() -> TestResult {
  let mut nodes = Vec::new();
  for seed in 1..=6 {
    nodes.push(node(seed).await?);
  }
  for n in &nodes[1..] {
    n.join(&[], &[parse_invite(&nodes[0].invite()?)?]).await;
  }

  let invite = nodes[2].invite()?;
  let newcomer = node(42).await?;
  assert_eq!(newcomer.join(&[], &[parse_invite(&invite)?]).await, 1);
  assert!(
    newcomer.dht().contacts() >= 5,
    "knows {}",
    newcomer.dht().contacts()
  );

  let folder = tempfile::tempdir()?;
  let cache = folder.path().join("peers");
  save_peers(&cache, &newcomer.dht().snapshot())?;
  newcomer.shutdown().await?;

  // The same node starts again with no invite, only its cache.
  let restarted = node(42).await?;
  let cached = load_peers(&cache)?;
  assert!(restarted.join(&cached, &[]).await >= 5);
  assert!(restarted.dht().contacts() >= 5);

  restarted.shutdown().await?;
  for n in nodes {
    n.shutdown().await?;
  }
  Ok(())
}

#[tokio::test]
async fn a_changed_invite_is_refused() -> TestResult {
  let n = node(9).await?;
  let invite = n.invite()?;
  assert!(parse_invite(&invite).is_ok());
  let mut chars: Vec<char> = invite.chars().collect();
  let last = chars.len() - 10;
  chars[last] = if chars[last] == 'A' { 'B' } else { 'A' };
  let changed: String = chars.into_iter().collect();
  assert!(parse_invite(&changed).is_err());
  assert!(parse_invite("not an invite").is_err());
  n.shutdown().await?;
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn peers_that_are_gone_do_not_hold_up_a_start() -> TestResult {
  let mut cached = Vec::new();
  for seed in 50..62 {
    let gone = node(seed).await?;
    cached.push(parse_invite(&gone.invite()?)?);
    gone.shutdown().await?;
  }
  let alive = node(62).await?;
  cached.push(parse_invite(&alive.invite()?)?);
  let starting = node(63).await?;
  let begun = std::time::Instant::now();
  assert_eq!(starting.join(&cached, &[]).await, 1);
  // Each peer that is gone costs a timeout of five seconds.
  assert!(
    begun.elapsed() < std::time::Duration::from_secs(20),
    "{:?}",
    begun.elapsed()
  );
  starting.shutdown().await?;
  alive.shutdown().await?;
  Ok(())
}

#[test]
fn the_seeds_and_relays_of_the_public_network_load() -> TestResult {
  let cfg = NetConfig {
    secret_key: [1; 32],
    address: AddressMode::Public,
    relays: PUBLIC_RELAYS.iter().map(|url| url.to_string()).collect(),
    bind: None,
    pow_nonce: None,
    dht_per_range: kimquy_net::DEFAULT_DHT_PER_RANGE,
    local_addresses: true,
    seeds: PUBLIC_SEEDS.iter().map(|seed| seed.to_string()).collect(),
    proxy: None,
    serve: Default::default(),
  };
  cfg.validate()?;
  assert_eq!(cfg.seeds()?.len(), PUBLIC_SEEDS.len());
  Ok(())
}

#[tokio::test]
async fn a_seed_name_lists_only_the_invites_that_verify() -> TestResult {
  let n = node(11).await?;
  let invite = n.invite()?;
  let mut forged: Vec<char> = invite.chars().collect();
  let at = forged.len() - 10;
  forged[at] = if forged[at] == 'A' { 'B' } else { 'A' };
  // A name may carry other TXT records, such as a site verification.
  let records = [
    "v=spf1 -all".to_string(),
    forged.into_iter().collect(),
    invite.clone(),
  ];
  let listed = invites_in_txt(records);
  assert_eq!(listed.len(), 1);
  assert_eq!(listed[0].public_key, n.public_key());
  n.shutdown().await?;
  Ok(())
}

#[test]
fn a_seed_is_an_invite_or_a_dns_name() {
  assert!(
    matches!(parse_seed("Seeds.Example.org."), Ok(Seed::Name(name)) if name == "seeds.example.org")
  );
  for refused in [
    "seeds",
    "seeds example.org",
    "-seeds.example.org",
    "kimquy1:broken",
  ] {
    assert!(parse_seed(refused).is_err(), "accepted {refused}");
  }
}
