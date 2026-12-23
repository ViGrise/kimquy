//! Operator options of the network layer and the Iroh endpoint they build.

use iroh::endpoint::{Builder, presets};

use crate::limits::ServeLimits;
use crate::work::MAX_BASE_BITS;
use iroh::{RelayMode, RelayUrl, SecretKey};

use crate::NetError;

/// `network.address`: whether peers may learn the node's IP address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AddressMode {
  /// Direct connections and hole punching, with relays as a fallback.
  #[default]
  Public,
  /// Relays only: the node opens no direct path, so peers see only the
  /// relay's address (`docs/network.md`, "Relay-fronted storage nodes").
  RelayOnly,
}

/// Network options of one node.
#[derive(Clone)]
pub struct NetConfig {
  /// The node's secret key; its public key is the NodeID.
  pub secret_key: [u8; 32],
  /// `network.address`.
  pub address: AddressMode,
  /// `network.relays`: relay URLs. Empty means no relays, so only direct
  /// connections work.
  pub relays: Vec<String>,
  /// Local address and port to bind for direct connections; any when `None`.
  pub bind: Option<std::net::SocketAddr>,
  /// Proof-of-work nonce for the node key (`dht::find_pow`); computed at
  /// start when `None`. Nodes keep it with their key.
  pub pow_nonce: Option<u64>,
  /// `network.dht_per_range`: DHT contacts per routing-table bucket from one
  /// IP range (/24, /48) or behind one relay. Raise it only on a private
  /// network where many nodes share a range.
  pub dht_per_range: usize,
  /// `network.local_addresses`: whether the address record lists addresses
  /// that only nodes on the same local network can use. Without them such
  /// nodes meet through a relay, and tell each other these addresses over
  /// their encrypted connection.
  pub local_addresses: bool,
  /// `network.seeds`: invite strings of nodes to join through.
  pub seeds: Vec<String>,
  /// HTTP CONNECT proxy that relay connections go through, such as the one
  /// a pluggable transport runs (`http://127.0.0.1:41234`).
  pub proxy: Option<String>,
  /// The `serve` options.
  pub serve: ServeLimits,
}

/// Default of [`NetConfig::dht_per_range`].
pub const DEFAULT_DHT_PER_RANGE: usize = 2;

impl std::fmt::Debug for NetConfig {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("NetConfig")
      .field("address", &self.address)
      .field("relays", &self.relays)
      .field("bind", &self.bind)
      .field("dht_per_range", &self.dht_per_range)
      .field("local_addresses", &self.local_addresses)
      .field("seeds", &self.seeds)
      .field("proxy", &self.proxy)
      .finish_non_exhaustive()
  }
}

impl NetConfig {
  /// Checks the options together, as the configuration loads.
  pub fn validate(&self) -> Result<(), NetError> {
    if self.address == AddressMode::RelayOnly && self.relays.is_empty() {
      return Err(NetError::Config(
        "network.address = \"relay-only\" needs at least one entry in network.relays".into(),
      ));
    }
    if self.address == AddressMode::RelayOnly && self.bind.is_some() {
      return Err(NetError::Config(
        "network.address = \"relay-only\" opens no direct path, so a bind address has no use"
          .into(),
      ));
    }
    if self.proxy.is_some() && self.address != AddressMode::RelayOnly {
      return Err(NetError::Config(
        "relay connections through a transport need network.address = \"relay-only\", so no direct path bypasses it".into(),
      ));
    }
    if self.dht_per_range == 0 {
      return Err(NetError::Config(
        "network.dht_per_range must be at least 1".into(),
      ));
    }
    if self.serve.work_bits > 0 && self.serve.reader_rate == 0 {
      return Err(NetError::Config(
        "serve.work_bits needs serve.reader_rate: without a limit, readers never queue".into(),
      ));
    }
    if self.serve.work_bits > MAX_BASE_BITS {
      return Err(NetError::Config(format!(
        "serve.work_bits is at most {MAX_BASE_BITS}"
      )));
    }
    if self.serve.peer_requests > 0 && self.serve.ban_time == 0 {
      return Err(NetError::Config(
        "serve.peer_requests needs serve.ban_time: a peer over it is banned for that long".into(),
      ));
    }
    self.seeds()?;
    self.relay_urls().map(|_| ())
  }

  /// The seeds, read and verified.
  pub fn seeds(&self) -> Result<Vec<crate::bootstrap::Seed>, NetError> {
    self
      .seeds
      .iter()
      .map(|seed| {
        crate::bootstrap::parse_seed(seed)
          .map_err(|e| NetError::Config(format!("network.seeds: {e}")))
      })
      .collect()
  }

  /// The verified address records of the seeds, with the invites that seed
  /// names list. A relay-only node looks up no name: a DNS query for a seed
  /// name tells whoever watches its network that it runs Kimquy.
  pub async fn seed_records(&self) -> Result<Vec<crate::dht::AddressRecord>, NetError> {
    let seeds = self.seeds()?;
    let lookup = self.address == AddressMode::Public;
    Ok(crate::bootstrap::resolve_seeds(&seeds, lookup).await)
  }

  pub(crate) fn relay_urls(&self) -> Result<Vec<RelayUrl>, NetError> {
    self
      .relays
      .iter()
      .map(|url| {
        url
          .parse()
          .map_err(|e| NetError::Config(format!("network.relays: {url}: {e}")))
      })
      .collect()
  }

  /// The Iroh endpoint builder for these options. It uses Kimquy's relays and
  /// no third-party address lookup, since Kimquy finds peers through its own DHT.
  pub fn endpoint_builder(&self) -> Result<Builder, NetError> {
    self.validate()?;
    let relays = self.relay_urls()?;
    let relay_mode = if relays.is_empty() {
      RelayMode::Disabled
    } else {
      RelayMode::custom(relays)
    };
    let mut builder = iroh::Endpoint::builder(presets::Minimal)
      .secret_key(SecretKey::from_bytes(&self.secret_key))
      .relay_mode(relay_mode);
    if let Some(proxy) = &self.proxy {
      let url: iroh::RelayUrl = proxy
        .parse()
        .map_err(|e| NetError::Config(format!("proxy {proxy}: {e}")))?;
      builder = builder.proxy_url((*url).clone());
    }
    builder = match self.address {
      AddressMode::Public => match self.bind {
        Some(addr) => builder
          .clear_ip_transports()
          .bind_addr(addr)
          .map_err(|e| NetError::Config(e.to_string()))?,
        None => builder,
      },
      // Without IP transports the node holds no UDP socket, so neither hole
      // punching nor port mapping can reveal its address.
      AddressMode::RelayOnly => builder
        .clear_ip_transports()
        .portmapper_config(iroh::endpoint::PortmapperConfig::Disabled),
    };
    Ok(builder)
  }
}
