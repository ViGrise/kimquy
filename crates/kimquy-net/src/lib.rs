//! Networking for Kimquy.
//!
//! Iroh endpoints with Kimquy's own relays, a Kademlia DHT over Iroh
//! connections ([`dht`]), and the fetch protocol that moves objects, shards
//! and catalog heads between nodes. What a node serves comes
//! from a [`Provider`], which decides what it may share (subscriptions,
//! blocklists, license rules); the network layer moves bytes and checks
//! object hashes. See `docs/design.md`, section 4.

pub mod audit;
pub mod bootstrap;
mod config;
pub mod dht;
mod protocol;

use std::fmt;
use std::io;
use std::sync::Arc;

use iroh::endpoint::{Builder, Connection, RecvStream, SendStream};
use iroh::protocol::{AcceptError, ProtocolHandler, Router};
use iroh::{Endpoint, EndpointAddr};
use kimquy_content::HASH_LEN;
use kimquy_content::cbor::CborError;
use kimquy_erasure::ShardId;

pub use config::{AddressMode, DEFAULT_DHT_PER_RANGE, NetConfig};
pub use iroh::EndpointAddr as PeerAddr;
pub use protocol::{FETCH_ALPN, Request};

use audit::{AUDIT_ALPN, Answer, Challenge, MAX_ANSWER};
use dht::{DHT_ALPN, Dht, DhtHandler, DhtLookup};
use protocol::{ERROR, FOUND, MAX_ERROR, MAX_REQUEST, NOT_FOUND};

/// Errors from the network layer.
#[derive(Debug, thiserror::Error)]
pub enum NetError {
  /// The network options are invalid.
  #[error("invalid network configuration: {0}")]
  Config(String),
  /// The endpoint could not start.
  #[error("cannot start the endpoint: {0}")]
  Bind(String),
  /// No connection to the peer could be made.
  #[error("cannot connect: {0}")]
  Connect(String),
  /// A stream failed while sending or receiving.
  #[error("stream failed: {0}")]
  Stream(String),
  /// A peer sent something the protocol does not allow.
  #[error("protocol error: {0}")]
  Protocol(String),
  /// The peer answered with an error.
  #[error("peer error: {0}")]
  Remote(String),
  /// A peer sent an object whose hash differs from the one asked for.
  #[error("the peer sent an object that does not match its hash")]
  HashMismatch,
}

impl From<CborError> for NetError {
  fn from(e: CborError) -> Self {
    Self::Protocol(e.0)
  }
}

pub(crate) fn stream_error(e: impl fmt::Display) -> NetError {
  NetError::Stream(e.to_string())
}

/// What a node serves to peers. Each method returns `None` for anything the
/// node does not hold or may not share. Methods run on a blocking thread.
pub trait Provider: Send + Sync + 'static {
  /// Bytes whose BLAKE3 hash is `hash`.
  fn object(&self, hash: &[u8; HASH_LEN]) -> io::Result<Option<Vec<u8>>>;
  /// A shard of a file.
  fn shard(&self, id: ShardId) -> io::Result<Option<Vec<u8>>>;
  /// What the node knows of a catalog's headers and branch roots.
  fn head(&self, catalog: &[u8; HASH_LEN]) -> io::Result<Option<Vec<u8>>>;
  /// The `(group, index)` of every shard of the file `content` the node can serve.
  fn held(&self, content: &[u8; HASH_LEN]) -> io::Result<Vec<(u32, u16)>> {
    let _ = content;
    Ok(Vec::new())
  }
  /// Merges a catalog head received from the DHT with the one kept for
  /// `catalog`, after checking it. Returns the head to keep, or `None` to
  /// refuse `incoming` and keep `existing`.
  fn merge_head(
    &self,
    catalog: &[u8; HASH_LEN],
    existing: Option<&[u8]>,
    incoming: &[u8],
  ) -> io::Result<Option<Vec<u8>>>;
}

/// A running node endpoint that serves its [`Provider`] and fetches from peers.
pub struct Network {
  router: Router,
  dht: Dht,
}

impl Network {
  /// Starts an endpoint for `config` that serves `provider`.
  pub async fn bind(config: &NetConfig, provider: Arc<dyn Provider>) -> Result<Self, NetError> {
    Self::bind_with(config, config.endpoint_builder()?, provider).await
  }

  /// Starts an endpoint from a prepared builder, such as one from
  /// [`NetConfig::endpoint_builder`] with test settings added.
  pub async fn bind_with(
    config: &NetConfig,
    builder: Builder,
    provider: Arc<dyn Provider>,
  ) -> Result<Self, NetError> {
    let nonce = match config.pow_nonce {
      Some(nonce) => nonce,
      None => {
        let public_key = *iroh::SecretKey::from_bytes(&config.secret_key)
          .public()
          .as_bytes();
        tokio::task::spawn_blocking(move || dht::find_pow(&public_key))
          .await
          .map_err(|e| NetError::Bind(e.to_string()))?
      }
    };
    let endpoint = builder
      .bind()
      .await
      .map_err(|e| NetError::Bind(e.to_string()))?;
    let dht = Dht::new(
      endpoint.clone(),
      nonce,
      config.dht_per_range,
      Arc::clone(&provider),
    )?;
    endpoint
      .address_lookup()
      .map_err(|e| NetError::Bind(e.to_string()))?
      .add(DhtLookup::new(&dht));
    let router = Router::builder(endpoint)
      .accept(
        AUDIT_ALPN,
        AuditHandler {
          provider: Arc::clone(&provider),
        },
      )
      .accept(FETCH_ALPN, FetchHandler { provider })
      .accept(DHT_ALPN, DhtHandler(dht.clone()))
      .spawn();
    Ok(Self { router, dht })
  }

  /// The node's view of the DHT.
  pub fn dht(&self) -> &Dht {
    &self.dht
  }

  /// An invite string others can use to join the network through this node.
  pub fn invite(&self) -> Result<String, NetError> {
    let record = self
      .dht
      .own_record()
      .ok_or_else(|| NetError::Config("the node has no address yet".into()))?;
    bootstrap::invite(&record)
  }

  /// Joins the DHT through the first sources that answer: `cached` peers
  /// from earlier runs, then `seeds` (parsed invite strings). Returns how
  /// many answered.
  pub async fn join(&self, cached: &[dht::AddressRecord], seeds: &[dht::AddressRecord]) -> usize {
    let addrs: Vec<EndpointAddr> = cached
      .iter()
      .chain(seeds)
      .filter(|r| r.public_key != self.public_key())
      .filter_map(|r| r.endpoint_addr().ok())
      .collect();
    self.dht.bootstrap(&addrs).await
  }

  /// The node's public key, which is also its Iroh endpoint ID. The
  /// node's DHT NodeID is derived from it.
  pub fn public_key(&self) -> [u8; 32] {
    *self.endpoint().id().as_bytes()
  }

  /// How peers reach this node now: its public key with its relay and, unless
  /// relay-only, its direct addresses.
  pub fn addr(&self) -> EndpointAddr {
    self.endpoint().addr()
  }

  /// Waits until the node can be reached: connected to a relay, or bound
  /// for direct connections when it uses no relays.
  pub async fn online(&self) {
    self.endpoint().online().await;
  }

  /// The underlying Iroh endpoint.
  pub fn endpoint(&self) -> &Endpoint {
    self.router.endpoint()
  }

  /// Opens a connection to a peer. A bare public key is resolved through the DHT.
  pub async fn connect(&self, addr: impl Into<EndpointAddr>) -> Result<Peer, NetError> {
    let connection = self
      .endpoint()
      .connect(addr, FETCH_ALPN)
      .await
      .map_err(|e| NetError::Connect(e.to_string()))?;
    Ok(Peer { connection })
  }

  /// Sends `challenge` to the holder at `addr`. Returns `None` when the
  /// holder says it does not have the shard. The caller checks the proofs
  /// and the deadline.
  pub async fn audit(
    &self,
    addr: impl Into<EndpointAddr>,
    challenge: &Challenge,
  ) -> Result<Option<Answer>, NetError> {
    let connection = self
      .endpoint()
      .connect(addr, AUDIT_ALPN)
      .await
      .map_err(|e| NetError::Connect(e.to_string()))?;
    let response = exchange(&connection, &challenge.encode()?, MAX_ANSWER).await?;
    response
      .map(|bytes| {
        let answer = Answer::decode(&bytes)?;
        if answer.nonce != challenge.nonce {
          return Err(NetError::Protocol("the answer echoes another nonce".into()));
        }
        Ok(answer)
      })
      .transpose()
  }

  /// Closes every connection and stops serving.
  pub async fn shutdown(self) -> Result<(), NetError> {
    self
      .router
      .shutdown()
      .await
      .map_err(|e| NetError::Bind(e.to_string()))
  }
}

/// A connection to one peer.
pub struct Peer {
  connection: Connection,
}

/// How a connection reaches a peer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
  /// A direct path from the peer's IP address.
  Direct(std::net::IpAddr),
  /// Through the relay at this URL.
  Relay(String),
}

impl Peer {
  /// How the connection reaches the peer: a direct path when one is open,
  /// since its address is the one the peer's packets come from, otherwise
  /// the relay. `None` while no path is open.
  pub fn route(&self) -> Option<Route> {
    let mut relay = None;
    for path in self.connection.paths().iter() {
      match path.remote_addr() {
        iroh::TransportAddr::Ip(addr) => return Some(Route::Direct(addr.ip())),
        iroh::TransportAddr::Relay(url) => relay = Some(Route::Relay(url.to_string())),
        _ => {}
      }
    }
    relay
  }

  /// The peer's public key, authenticated by the connection handshake.
  pub fn public_key(&self) -> [u8; 32] {
    *self.connection.remote_id().as_bytes()
  }

  /// The underlying connection.
  pub fn connection(&self) -> &Connection {
    &self.connection
  }

  /// Sends `request` and returns the bytes, or `None` when the peer does not have them.
  pub async fn fetch(&self, request: Request) -> Result<Option<Vec<u8>>, NetError> {
    exchange(&self.connection, &request.encode()?, request.max_response()).await
  }

  /// Fetches the bytes whose BLAKE3 hash is `hash`, and checks them.
  pub async fn object(&self, hash: &[u8; HASH_LEN]) -> Result<Option<Vec<u8>>, NetError> {
    let bytes = self.fetch(Request::Object(*hash)).await?;
    if let Some(bytes) = &bytes
      && blake3::hash(bytes).as_bytes() != hash
    {
      return Err(NetError::HashMismatch);
    }
    Ok(bytes)
  }

  /// Fetches a shard. The caller checks it against the layout record.
  pub async fn shard(&self, id: ShardId) -> Result<Option<Vec<u8>>, NetError> {
    self.fetch(Request::Shard(id)).await
  }

  /// The `(group, index)` of every shard of `content` the peer can serve.
  pub async fn held(&self, content: &[u8; HASH_LEN]) -> Result<Vec<(u32, u16)>, NetError> {
    match self.fetch(Request::Held(*content)).await? {
      Some(bytes) => protocol::decode_held(&bytes),
      None => Ok(Vec::new()),
    }
  }

  /// Fetches what the peer knows of a catalog. The catalog layer verifies it.
  pub async fn head(&self, catalog: &[u8; HASH_LEN]) -> Result<Option<Vec<u8>>, NetError> {
    self.fetch(Request::Head(*catalog)).await
  }
}

#[derive(Clone)]
struct FetchHandler {
  provider: Arc<dyn Provider>,
}

impl fmt::Debug for FetchHandler {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("FetchHandler")
  }
}

impl ProtocolHandler for FetchHandler {
  async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
    // Each request has its own stream, so a slow request does not hold up others.
    while let Ok((send, recv)) = connection.accept_bi().await {
      let provider = Arc::clone(&self.provider);
      tokio::spawn(async move {
        // A failed stream concerns only the peer that opened it.
        let _ = serve(provider, send, recv).await;
      });
    }
    Ok(())
  }
}

/// Sends one request on a new stream and reads the status and payload.
async fn exchange(
  connection: &Connection,
  request: &[u8],
  max_response: usize,
) -> Result<Option<Vec<u8>>, NetError> {
  let (mut send, mut recv) = connection.open_bi().await.map_err(stream_error)?;
  send.write_all(request).await.map_err(stream_error)?;
  send.finish().map_err(stream_error)?;
  let response = recv
    .read_to_end(1 + max_response)
    .await
    .map_err(stream_error)?;
  match response.split_first() {
    Some((&FOUND, bytes)) => Ok(Some(bytes.to_vec())),
    Some((&NOT_FOUND, [])) => Ok(None),
    Some((&ERROR, message)) => Err(NetError::Remote(
      String::from_utf8_lossy(&message[..message.len().min(MAX_ERROR)]).into_owned(),
    )),
    _ => Err(NetError::Protocol("unknown response".into())),
  }
}

/// Writes a status byte and payload and waits until the peer has them.
async fn respond(mut send: SendStream, status: u8, payload: &[u8]) -> Result<(), NetError> {
  send.write_all(&[status]).await.map_err(stream_error)?;
  send.write_all(payload).await.map_err(stream_error)?;
  send.finish().map_err(stream_error)?;
  // Waits until the peer has the whole response before the stream is dropped.
  let _ = send.stopped().await;
  Ok(())
}

async fn serve(
  provider: Arc<dyn Provider>,
  send: SendStream,
  mut recv: RecvStream,
) -> Result<(), NetError> {
  let request = recv.read_to_end(MAX_REQUEST).await.map_err(stream_error)?;
  let (status, payload) = match Request::decode(&request) {
    Err(e) => (ERROR, e.to_string().into_bytes()),
    Ok(request) => {
      match tokio::task::spawn_blocking(move || answer(provider.as_ref(), request)).await {
        Ok(Ok(Some(bytes))) => (FOUND, bytes),
        Ok(Ok(None)) => (NOT_FOUND, Vec::new()),
        // Provider errors stay on this node: they may name local paths.
        Ok(Err(_)) | Err(_) => (ERROR, b"the peer could not read it".to_vec()),
      }
    }
  };
  respond(send, status, &payload).await
}

fn answer(provider: &dyn Provider, request: Request) -> io::Result<Option<Vec<u8>>> {
  match request {
    Request::Object(hash) => provider.object(&hash),
    Request::Shard(id) => provider.shard(id),
    Request::Head(catalog) => provider.head(&catalog),
    Request::Held(content) => protocol::encode_held(provider.held(&content)?)
      .map(Some)
      .map_err(io::Error::other),
  }
}

#[derive(Clone)]
struct AuditHandler {
  provider: Arc<dyn Provider>,
}

impl fmt::Debug for AuditHandler {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("AuditHandler")
  }
}

impl ProtocolHandler for AuditHandler {
  async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
    while let Ok((send, mut recv)) = connection.accept_bi().await {
      let provider = Arc::clone(&self.provider);
      tokio::spawn(async move {
        let Ok(request) = recv.read_to_end(MAX_REQUEST).await else {
          return;
        };
        let (status, payload) = match Challenge::decode(&request) {
          Err(e) => (ERROR, e.to_string().into_bytes()),
          Ok(challenge) => {
            match tokio::task::spawn_blocking(move || prove(provider.as_ref(), challenge)).await {
              Ok(Ok(Some(bytes))) => (FOUND, bytes),
              Ok(Ok(None)) => (NOT_FOUND, Vec::new()),
              Ok(Err(e)) => (ERROR, e.to_string().into_bytes()),
              Err(_) => (ERROR, b"the peer could not read it".to_vec()),
            }
          }
        };
        let _ = respond(send, status, &payload).await;
      });
    }
    Ok(())
  }
}

/// Answers a challenge from the shard the provider holds, rehashing it to
/// build the proofs.
fn prove(provider: &dyn Provider, challenge: Challenge) -> Result<Option<Vec<u8>>, NetError> {
  let shard = provider
    .shard(challenge.shard)
    .map_err(|_| NetError::Remote("the peer could not read it".into()))?;
  let Some(shard) = shard else {
    return Ok(None);
  };
  let proofs = kimquy_content::proof::prove_chunks(&shard, &challenge.chunks)
    .ok_or_else(|| NetError::Protocol("a chunk lies past the end of the shard".into()))?;
  Answer {
    nonce: challenge.nonce,
    proofs,
  }
  .encode()
  .map(Some)
}
