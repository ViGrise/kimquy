//! A Kademlia DHT whose messages travel over Iroh connections.
//!
//! NodeIDs are BLAKE3 hashes of node keys, each with a proof of work. The DHT
//! keeps three kinds of value: address records under NodeIDs, holder
//! records under CatalogIDs, and catalog heads under CatalogIDs, which the
//! [`Provider`] checks and merges. Lookups follow [`PATHS`] disjoint paths
//! until the [`K`] closest nodes of each path have answered.

mod lookup;
mod message;
mod records;
mod store;
mod table;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::protocol::{AcceptError, ProtocolHandler};
use iroh::{Endpoint, EndpointAddr, SecretKey};
use tokio::task::JoinSet;

pub(crate) use lookup::DhtLookup;
pub use message::{DHT_ALPN, DhtRequest, DhtResponse, Query};
pub use records::{AddressRecord, HolderRecord, NodeId, POW_BITS, find_pow, pow_valid};
pub use store::ValueKind;

use crate::{NetError, Provider, stream_error};
use message::{MAX_HEAD, MAX_REQUEST, MAX_RESPONSE};
use store::{RecordStore, is_current};
use table::RoutingTable;

/// Contacts per bucket, and nodes that keep each value.
pub const K: usize = 20;
/// Disjoint paths of a lookup; each queries one node at a time.
pub const PATHS: usize = 3;
/// How long a node may take to answer one request; it allows for one relay hop.
const RPC_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a node that did not answer is left out of lookups, unless it
/// is heard from first.
const UNREACHABLE_FOR: Duration = Duration::from_secs(10 * 60);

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
  own: NodeId,
  provider: Arc<dyn Provider>,
  table: Mutex<RoutingTable>,
  store: Mutex<RecordStore>,
  connections: Mutex<HashMap<[u8; 32], Connection>>,
  /// Nodes whose last request failed, and when.
  unreachable: Mutex<HashMap<NodeId, std::time::Instant>>,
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
    per_range: usize,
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
        own,
        provider,
        table: Mutex::new(RoutingTable::new(own, per_range)),
        store: Mutex::new(RecordStore::default()),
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
  /// addresses. `None` until the node has a relay or a direct address.
  pub fn own_record(&self) -> Option<AddressRecord> {
    let addr = self.inner.endpoint.addr();
    let relay = addr.relay_urls().next().map(|u| u.to_string());
    let addrs = addr.ip_addrs().copied().collect();
    let record =
      AddressRecord::sign(&self.inner.secret, self.inner.nonce, relay, addrs, now()).ok()?;
    record.verify().ok().map(|()| record)
  }

  /// Joins the DHT through `seeds`, then looks up this node's own ID so its
  /// neighbors learn it. Returns how many seeds answered.
  pub async fn bootstrap(&self, seeds: &[EndpointAddr]) -> usize {
    let mut answered = 0;
    for seed in seeds {
      if self.rpc(seed, Query::Ping).await.is_ok() {
        answered += 1;
      }
    }
    self.lookup(self.inner.own, None).await;
    answered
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
      return record.endpoint_addr().ok();
    }
    let (_, values) = self.lookup(node, Some((ValueKind::Address, node.0))).await;
    values
      .iter()
      .filter_map(|bytes| AddressRecord::decode(bytes).ok())
      .filter(|r| r.public_key == *public_key && is_current(r.time, now()))
      .max_by_key(|r| r.time)
      .and_then(|r| r.endpoint_addr().ok())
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

  /// Current holder records of `catalog`, the newest per holder.
  pub async fn holders(&self, catalog: [u8; 32]) -> Vec<HolderRecord> {
    let (_, values) = self
      .lookup(NodeId(catalog), Some((ValueKind::Holder, catalog)))
      .await;
    let mut newest: HashMap<[u8; 32], HolderRecord> = HashMap::new();
    for record in values.iter().filter_map(|b| HolderRecord::decode(b).ok()) {
      if record.catalog == catalog
        && is_current(record.time, now())
        && newest
          .get(&record.public_key)
          .is_none_or(|r| r.time < record.time)
      {
        newest.insert(record.public_key, record);
      }
    }
    newest.into_values().collect()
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
      for value in values {
        if let Ok(Some(kept)) = provider.merge_head(&catalog, merged.as_deref(), &value) {
          merged = Some(kept);
        }
      }
      merged
    })
    .await
    .map_err(|e| NetError::Stream(e.to_string()))
  }

  /// Drops stored records whose time to live has passed.
  pub fn expire(&self) {
    lock(&self.inner.store).expire(now());
  }

  async fn store_everywhere(&self, kind: ValueKind, key: [u8; 32], value: Vec<u8>) -> usize {
    let (closest, _) = self.lookup(NodeId(key), None).await;
    let mut stored = usize::from(self.store_local(kind, key, value.clone()).await);
    let mut calls = JoinSet::new();
    for record in closest {
      let dht = self.clone();
      let query = Query::Store(kind, key, value.clone());
      calls.spawn(async move {
        let addr = record.endpoint_addr().ok()?;
        dht.rpc(&addr, query).await.ok().map(|r| r.stored)
      });
    }
    while let Some(result) = calls.join_next().await {
      stored += usize::from(matches!(result, Ok(Some(true))));
    }
    stored
  }

  /// Iterative lookup over [`PATHS`] disjoint paths, as in S/Kademlia. Each
  /// path keeps its own shortlist and no node is queried by two paths, so
  /// nodes that answer with each other's contacts can capture only the paths
  /// that reach them. Returns the [`K`] closest nodes that answered on any
  /// path and, when `value` is set, every value they returned for it.
  async fn lookup(
    &self,
    target: NodeId,
    value: Option<(ValueKind, [u8; 32])>,
  ) -> (Vec<AddressRecord>, Vec<Vec<u8>>) {
    type Shortlist = BTreeMap<[u8; 32], AddressRecord>;
    let mut paths: Vec<Shortlist> = vec![Shortlist::new(); PATHS];
    let start = lock(&self.inner.table).closest(&target, K);
    for (n, record) in start.into_iter().enumerate() {
      paths[n % PATHS].insert(record.node_id().distance(&target), record);
    }
    let mut used = HashSet::new();
    let mut answered: Shortlist = BTreeMap::new();
    let mut values = Vec::new();
    if let Some((kind, key)) = value {
      values.extend(lock(&self.inner.store).values(kind, &key));
    }
    let query = match value {
      Some((kind, key)) => Query::FindValue(kind, key),
      None => Query::FindNode(target),
    };
    // Each path sends its next query as soon as its last one ends, so a node
    // that does not answer holds up only its own path.
    let mut calls = JoinSet::new();
    let mut busy = [false; PATHS];
    loop {
      for (path, shortlist) in paths.iter().enumerate() {
        if busy[path] {
          continue;
        }
        let next = shortlist
          .values()
          .take(K)
          .find(|r| !used.contains(&r.node_id()) && !self.recently_unreachable(&r.node_id()))
          .cloned();
        let Some(record) = next else { continue };
        used.insert(record.node_id());
        busy[path] = true;
        let dht = self.clone();
        let query = query.clone();
        calls.spawn(async move {
          let result = match record.endpoint_addr() {
            Ok(addr) => dht.rpc(&addr, query).await,
            Err(e) => Err(e),
          };
          (path, record, result)
        });
      }
      let Some(Ok((path, record, result))) = calls.join_next().await else {
        break;
      };
      busy[path] = false;
      let distance = record.node_id().distance(&target);
      match result {
        Ok(response) => {
          values.extend(response.values);
          for node in response.nodes {
            if node.node_id() != self.inner.own {
              paths[path]
                .entry(node.node_id().distance(&target))
                .or_insert(node);
            }
          }
          answered.insert(distance, record);
        }
        Err(_) => {
          paths[path].remove(&distance);
          lock(&self.inner.table).remove(&record.node_id());
        }
      }
    }
    (answered.into_values().take(K).collect(), values)
  }

  fn recently_unreachable(&self, node: &NodeId) -> bool {
    lock(&self.inner.unreachable)
      .get(node)
      .is_some_and(|at| at.elapsed() < UNREACHABLE_FOR)
  }

  /// Sends one request and learns the peer's contact from the answer.
  async fn rpc(&self, addr: &EndpointAddr, query: Query) -> Result<DhtResponse, NetError> {
    let request = DhtRequest {
      from: self.own_record(),
      query,
    };
    let result = tokio::time::timeout(RPC_TIMEOUT, self.exchange(addr, &request)).await;
    let response = match result {
      Ok(Ok(response)) => response,
      Ok(Err(e)) => {
        self.unreachable(addr);
        return Err(e);
      }
      Err(_) => {
        self.unreachable(addr);
        return Err(NetError::Stream("the peer did not answer in time".into()));
      }
    };
    lock(&self.inner.unreachable).remove(&NodeId::of(addr.id.as_bytes()));
    if let Some(from) = &response.from
      && from.public_key == *addr.id.as_bytes()
    {
      lock(&self.inner.table).insert(from.clone());
    }
    Ok(response)
  }

  fn unreachable(&self, addr: &EndpointAddr) {
    lock(&self.inner.connections).remove(addr.id.as_bytes());
    lock(&self.inner.unreachable).insert(NodeId::of(addr.id.as_bytes()), std::time::Instant::now());
  }

  async fn exchange(
    &self,
    addr: &EndpointAddr,
    request: &DhtRequest,
  ) -> Result<DhtResponse, NetError> {
    let connection = self.connection(addr).await?;
    let (mut send, mut recv) = connection.open_bi().await.map_err(stream_error)?;
    send
      .write_all(&request.encode()?)
      .await
      .map_err(stream_error)?;
    send.finish().map_err(stream_error)?;
    let bytes = recv.read_to_end(MAX_RESPONSE).await.map_err(stream_error)?;
    DhtResponse::decode(&bytes)
  }

  async fn connection(&self, addr: &EndpointAddr) -> Result<Connection, NetError> {
    let key = *addr.id.as_bytes();
    let cached = lock(&self.inner.connections).get(&key).cloned();
    if let Some(connection) = cached
      && connection.close_reason().is_none()
    {
      return Ok(connection);
    }
    let connection = self
      .inner
      .endpoint
      .connect(addr.clone(), DHT_ALPN)
      .await
      .map_err(|e| NetError::Connect(e.to_string()))?;
    lock(&self.inner.connections).insert(key, connection.clone());
    Ok(connection)
  }

  /// Answers one request from the peer with `peer_key`.
  async fn answer(&self, peer_key: [u8; 32], request: DhtRequest) -> DhtResponse {
    // Only a record that belongs to the connected peer enters the table.
    if let Some(from) = request.from.filter(|r| r.public_key == peer_key) {
      lock(&self.inner.unreachable).remove(&from.node_id());
      lock(&self.inner.table).insert(from);
    }
    let mut response = DhtResponse {
      from: self.own_record(),
      ..DhtResponse::default()
    };
    match request.query {
      Query::Ping => {}
      Query::FindNode(target) => response.nodes = lock(&self.inner.table).closest(&target, K),
      Query::FindValue(kind, key) => {
        response.values = lock(&self.inner.store).values(kind, &key);
        response.nodes = lock(&self.inner.table).closest(&NodeId(key), K);
      }
      Query::Store(kind, key, value) => response.stored = self.store_local(kind, key, value).await,
    }
    response
  }

  /// Keeps a value after checking it: records must be signed by the node
  /// they name and filed under their own key; heads go through the provider.
  async fn store_local(&self, kind: ValueKind, key: [u8; 32], value: Vec<u8>) -> bool {
    let now = now();
    match kind {
      ValueKind::Address => match AddressRecord::decode(&value) {
        Ok(record) if record.node_id().0 == key => {
          lock(&self.inner.store).put_address(key, &record, value, now)
        }
        _ => false,
      },
      ValueKind::Holder => match HolderRecord::decode(&value) {
        Ok(record) if record.catalog == key => {
          lock(&self.inner.store).put_holder(&record, value, now)
        }
        _ => false,
      },
      ValueKind::Head => {
        if value.len() > MAX_HEAD {
          return false;
        }
        let existing = lock(&self.inner.store).head(&key).map(<[u8]>::to_vec);
        let provider = Arc::clone(&self.inner.provider);
        let merged = tokio::task::spawn_blocking(move || {
          provider.merge_head(&key, existing.as_deref(), &value)
        })
        .await;
        match merged {
          Ok(Ok(Some(kept))) => lock(&self.inner.store).put_head(key, kept, now),
          _ => false,
        }
      }
    }
  }
}

/// Serves DHT requests on [`DHT_ALPN`].
#[derive(Debug, Clone)]
pub(crate) struct DhtHandler(pub(crate) Dht);

impl ProtocolHandler for DhtHandler {
  async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
    let peer_key = *connection.remote_id().as_bytes();
    while let Ok((send, recv)) = connection.accept_bi().await {
      let dht = self.0.clone();
      tokio::spawn(async move {
        // A failed stream concerns only the peer that opened it.
        let _ = serve(dht, peer_key, send, recv).await;
      });
    }
    Ok(())
  }
}

async fn serve(
  dht: Dht,
  peer_key: [u8; 32],
  mut send: SendStream,
  mut recv: RecvStream,
) -> Result<(), NetError> {
  let bytes = recv.read_to_end(MAX_REQUEST).await.map_err(stream_error)?;
  let response = dht.answer(peer_key, DhtRequest::decode(&bytes)?).await;
  send
    .write_all(&response.encode()?)
    .await
    .map_err(stream_error)?;
  send.finish().map_err(stream_error)?;
  let _ = send.stopped().await;
  Ok(())
}
