//! A Kademlia DHT whose messages travel over Iroh connections.
//!
//! NodeIDs are BLAKE3 hashes of node keys, each with a proof of work. The DHT
//! keeps three kinds of value: address records under NodeIDs, holder
//! records under CatalogIDs, and catalog heads under CatalogIDs, which the
//! [`Provider`] checks and merges. Lookups follow [`PATHS`] disjoint paths
//! until the [`K`] closest nodes of each path have answered.

mod handler;
mod lookup;
mod message;
mod records;
mod rpc;
mod search;
mod store;
mod table;

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use iroh::endpoint::Connection;
use iroh::{Endpoint, EndpointAddr, RelayUrl, SecretKey};

pub(crate) use handler::DhtHandler;
pub(crate) use lookup::DhtLookup;
pub use message::{DHT_ALPN, DhtRequest, DhtResponse, Query};
pub use records::{AddressRecord, HolderRecord, NodeId, POW_BITS, find_pow, pow_valid};
pub(crate) use records::{check, closed, leading_zero_bits, signature, signed, verify};
pub use store::ValueKind;

use crate::peer::is_local;
use crate::{NetConfig, NetError, Provider};
use message::MAX_HEAD;
use records::MAX_ADDRS;
use store::{RecordStore, is_current};
use table::RoutingTable;

/// Contacts per bucket, and nodes that keep each value.
pub const K: usize = 20;
/// Disjoint paths of a lookup; each queries one node at a time.
pub const PATHS: usize = 3;
/// How long a node that did not answer is left out of lookups, unless it
/// is heard from first.
const UNREACHABLE_FOR: Duration = Duration::from_secs(10 * 60);
/// How long a connection that carries no request stays open.
const IDLE_FOR: Duration = Duration::from_secs(5 * 60);
/// Connections kept open for the next request.
const MAX_CONNECTIONS: usize = 256;
/// Holders of one catalog that are taken from the answers.
const MOST_HOLDERS: usize = 512;

/// One node's view of the DHT. Cloning shares it.
#[derive(Clone)]
pub struct Dht {
  inner: Arc<Inner>,
}

impl Dht {
  pub(crate) fn downgrade(&self) -> std::sync::Weak<Inner> {
    Arc::downgrade(&self.inner)
  }

  pub(crate) fn upgrade(weak: &std::sync::Weak<Inner>) -> Option<Self> {
    weak.upgrade().map(|inner| Self { inner })
  }
}

pub(crate) struct Inner {
  endpoint: Endpoint,
  secret: SecretKey,
  nonce: u64,
  local_addresses: bool,
  /// The relays this node uses, any of which may be a peer's home by now.
  relays: Vec<RelayUrl>,
  own: NodeId,
  provider: Arc<dyn Provider>,
  table: Mutex<RoutingTable>,
  store: Mutex<RecordStore>,
  /// Connections to nodes, and when each was used last.
  connections: Mutex<HashMap<[u8; 32], (Connection, Instant)>>,
  /// Nodes whose last request failed, and when.
  unreachable: Mutex<HashMap<NodeId, Instant>>,
}

impl fmt::Debug for Dht {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("Dht")
      .field("own", &self.inner.own)
      .finish_non_exhaustive()
  }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
  // A panic while holding the lock leaves plain data, which stays usable.
  mutex
    .lock()
    .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) fn now() -> u64 {
  SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_or(0, |d| d.as_secs())
}

impl Dht {
  pub(crate) fn new(
    endpoint: Endpoint,
    nonce: u64,
    config: &NetConfig,
    provider: Arc<dyn Provider>,
  ) -> Result<Self, NetError> {
    let secret = endpoint.secret_key().clone();
    let public_key = *secret.public().as_bytes();
    if !pow_valid(&public_key, nonce) {
      return Err(NetError::Config(
        "the proof-of-work nonce does not match the node key".into(),
      ));
    }
    let own = NodeId::of(&public_key);
    Ok(Self {
      inner: Arc::new(Inner {
        endpoint,
        secret,
        nonce,
        local_addresses: config.local_addresses,
        relays: config.relay_urls()?,
        own,
        provider,
        table: Mutex::new(RoutingTable::new(
          own,
          config.dht_per_range,
          config.local_addresses,
        )),
        store: Mutex::new(RecordStore::new(own)),
        connections: Mutex::new(HashMap::new()),
        unreachable: Mutex::new(HashMap::new()),
      }),
    })
  }

  /// This node's NodeID.
  pub fn node_id(&self) -> NodeId {
    self.inner.own
  }

  /// Number of contacts in the routing table.
  pub fn contacts(&self) -> usize {
    lock(&self.inner.table).len()
  }

  /// Every contact in the routing table, newest address record first, for the
  /// peer cache.
  pub fn snapshot(&self) -> Vec<AddressRecord> {
    lock(&self.inner.table).snapshot()
  }

  /// Relay URLs of the node's contacts. Each contact's address record names
  /// its home relay, so nodes learn relays from each other as they talk.
  pub fn known_relays(&self) -> Vec<String> {
    let mut relays: Vec<String> = self
      .snapshot()
      .into_iter()
      .filter_map(|r| r.relay)
      .collect();
    relays.sort();
    relays.dedup();
    relays
  }

  /// This node's signed address record, from the endpoint's current
  /// addresses. `None` until the node has a relay or a direct address that the
  /// record may list. It lists local addresses only when the operator wants
  /// that.
  pub fn own_record(&self) -> Option<AddressRecord> {
    let addr = self.inner.endpoint.addr();
    let relay = addr.relay_urls().next().map(|u| u.to_string());
    let mut addrs: Vec<_> = addr.ip_addrs().copied().collect();
    // A machine may have more addresses than a record takes; the ones that
    // others can use go first.
    addrs.sort_by_key(|addr| is_local(addr.ip()));
    if !self.inner.local_addresses {
      addrs.retain(|addr| !is_local(addr.ip()));
    }
    addrs.truncate(MAX_ADDRS);
    let record =
      AddressRecord::sign(&self.inner.secret, self.inner.nonce, relay, addrs, now()).ok()?;
    record.verify().ok().map(|()| record)
  }

  /// Joins the DHT through `seeds`, then looks up this node's own ID so its
  /// neighbors learn it. Returns how many seeds answered.
  pub async fn bootstrap(&self, seeds: &[EndpointAddr]) -> usize {
    // All at once: after a long time away most of a peer cache may be gone,
    // and each peer that is gone takes a whole timeout.
    let pings = seeds.iter().map(|seed| self.rpc(seed, Query::Ping));
    let answers = n0_future::join_all(pings).await;
    let answered = answers.iter().filter(|answer| answer.is_ok()).count();
    self.lookup(self.inner.own, None).await;
    answered
  }

  /// Whether the node at `addr` answers.
  pub async fn ping(&self, addr: &EndpointAddr) -> bool {
    self.rpc(addr, Query::Ping).await.is_ok()
  }

  /// The [`K`] nodes closest to `target` that answered.
  pub async fn find_node(&self, target: NodeId) -> Vec<AddressRecord> {
    self.lookup(target, None).await.0
  }

  /// How to reach the node with `public_key`: from the routing table, or
  /// from the newest address record in the DHT.
  pub async fn resolve(&self, public_key: &[u8; 32]) -> Option<EndpointAddr> {
    let node = NodeId::of(public_key);
    if let Some(record) = lock(&self.inner.table).get(&node).cloned() {
      return record.endpoint_addr().ok().map(|addr| self.any_relay(addr));
    }
    let (_, values) = self.lookup(node, Some((ValueKind::Address, node.0))).await;
    values
      .iter()
      .flatten()
      .filter_map(|bytes| AddressRecord::decode(bytes).ok())
      .filter(|r| r.public_key == *public_key && is_current(r.time, now()))
      .max_by_key(|r| r.time)
      .and_then(|r| r.endpoint_addr().ok())
      .map(|addr| self.any_relay(addr))
  }

  /// `addr` with the relays of this node added when it names a relay. A node
  /// moves to whichever of its relays is fastest, so a record names the home
  /// it had when it was signed, and nodes of one network share their relays.
  fn any_relay(&self, addr: EndpointAddr) -> EndpointAddr {
    if addr.relay_urls().next().is_none() {
      return addr;
    }
    let relays = self.inner.relays.iter().cloned();
    relays.fold(addr, EndpointAddr::with_relay_url)
  }

  /// Publishes this node's address record. Returns how many nodes kept it.
  pub async fn publish_address(&self) -> Result<usize, NetError> {
    let record = self
      .own_record()
      .ok_or_else(|| NetError::Config("the node has no address to publish".into()))?;
    let key = self.inner.own.0;
    Ok(
      self
        .store_everywhere(ValueKind::Address, key, record.encode()?)
        .await,
    )
  }

  /// Announces that this node holds content of `catalog`. Returns how many
  /// nodes kept the record. Nodes publish again before the record expires.
  pub async fn announce_holder(
    &self,
    catalog: [u8; 32],
    capacity: u64,
    country: Option<String>,
    network: Option<String>,
  ) -> Result<usize, NetError> {
    let record = HolderRecord::sign(
      &self.inner.secret,
      self.inner.nonce,
      catalog,
      capacity,
      country,
      network,
      now(),
    )?;
    Ok(
      self
        .store_everywhere(ValueKind::Holder, catalog, record.encode()?)
        .await,
    )
  }

  /// Current holder records of `catalog`, the newest per holder. Of more than
  /// a catalog needs, those that the most nodes list come first, since one
  /// node may answer with any number of holders that it made up.
  pub async fn holders(&self, catalog: [u8; 32]) -> Vec<HolderRecord> {
    let (_, values) = self
      .lookup(NodeId(catalog), Some((ValueKind::Holder, catalog)))
      .await;
    let mut newest: HashMap<[u8; 32], (usize, HolderRecord)> = HashMap::new();
    for answer in values {
      let mut listed = HashSet::new();
      let records = answer
        .iter()
        .take(MOST_HOLDERS)
        .filter_map(|bytes| HolderRecord::decode(bytes).ok())
        .filter(|record| record.catalog == catalog && is_current(record.time, now()));
      for record in records {
        let once = usize::from(listed.insert(record.public_key));
        match newest.entry(record.public_key) {
          Entry::Vacant(entry) => {
            entry.insert((once, record));
          }
          Entry::Occupied(mut entry) => {
            let (nodes, known) = entry.get_mut();
            *nodes += once;
            if known.time < record.time {
              *known = record;
            }
          }
        }
      }
    }
    let mut holders: Vec<_> = newest.into_values().collect();
    holders.sort_by_key(|(nodes, _)| std::cmp::Reverse(*nodes));
    holders.truncate(MOST_HOLDERS);
    holders.into_iter().map(|(_, record)| record).collect()
  }

  /// Publishes a catalog head. Returns how many nodes kept it.
  pub async fn publish_head(&self, catalog: [u8; 32], head: Vec<u8>) -> Result<usize, NetError> {
    if head.len() > MAX_HEAD {
      return Err(NetError::Protocol(
        "catalog head too large for the DHT".into(),
      ));
    }
    Ok(self.store_everywhere(ValueKind::Head, catalog, head).await)
  }

  /// The catalog head merged from every answer, as the [`Provider`] merges heads.
  pub async fn head(&self, catalog: [u8; 32]) -> Result<Option<Vec<u8>>, NetError> {
    let (_, values) = self
      .lookup(NodeId(catalog), Some((ValueKind::Head, catalog)))
      .await;
    let provider = Arc::clone(&self.inner.provider);
    tokio::task::spawn_blocking(move || {
      let mut merged: Option<Vec<u8>> = None;
      for value in values.into_iter().flatten() {
        if let Ok(Some(kept)) = provider.merge_head(&catalog, merged.as_deref(), &value) {
          merged = Some(kept);
        }
      }
      merged
    })
    .await
    .map_err(|e| NetError::Stream(e.to_string()))
  }

  /// Drops stored records whose time to live has passed, and what it knows
  /// of nodes it has not needed for a while.
  pub fn expire(&self) {
    lock(&self.inner.store).expire(now());
    lock(&self.inner.unreachable).retain(|_, at| at.elapsed() < UNREACHABLE_FOR);
    self.close_idle();
  }
}
