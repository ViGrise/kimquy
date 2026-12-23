//! [`Peer`]: a connection to one peer, and the [`Route`] it takes.

use std::time::Duration;

use iroh::endpoint::Connection;
use kimquy_content::HASH_LEN;
use kimquy_erasure::{HeldShards, ShardId};

use crate::exchange::exchange;
use crate::{NetError, OBJECT_PART, Request, protocol};

/// Most bytes of an object whose size the caller cannot foresee, such as a
/// catalog tree node.
pub const MAX_SMALL_OBJECT: u64 = 64 << 20;
/// Most parts of a list of held shards, those of a file of about 15 million
/// groups, so a peer cannot fill the memory of the node that asks.
const MAX_HELD_PARTS: usize = 256;

/// A connection to one peer.
pub struct Peer {
  pub(crate) connection: Connection,
}

/// How a connection reaches a peer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
  /// A direct path from the peer's IP address.
  Direct(std::net::IpAddr),
  /// Through the relay at this URL.
  Relay(String),
}

/// The route a path to `address` takes.
pub(crate) fn route_of(address: &iroh::TransportAddr) -> Option<Route> {
  match address {
    iroh::TransportAddr::Ip(address) => Some(Route::Direct(address.ip())),
    iroh::TransportAddr::Relay(url) => Some(Route::Relay(url.to_string())),
    _ => None,
  }
}

impl Peer {
  /// How the connection reaches the peer: a direct path when one is open,
  /// since its address is the one the peer's packets come from, otherwise
  /// the relay. `None` while no path is open.
  pub fn route(&self) -> Option<Route> {
    let mut relay = None;
    for path in self.connection.paths().iter() {
      match route_of(path.remote_addr()) {
        Some(Route::Relay(url)) => relay = Some(Route::Relay(url)),
        Some(direct) => return Some(direct),
        None => {}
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

  /// Fetches the bytes whose BLAKE3 hash is `hash`, up to
  /// [`MAX_SMALL_OBJECT`] of them, and checks them.
  pub async fn object(&self, hash: &[u8; HASH_LEN]) -> Result<Option<Vec<u8>>, NetError> {
    self.object_within(hash, MAX_SMALL_OBJECT, None).await
  }

  /// Fetches the bytes whose BLAKE3 hash is `hash`, part by part, and checks
  /// them. Fails when they are more than `most`, or when a part takes longer
  /// than `patience`.
  pub async fn object_within(
    &self,
    hash: &[u8; HASH_LEN],
    most: u64,
    patience: Option<Duration>,
  ) -> Result<Option<Vec<u8>>, NetError> {
    let mut bytes = Vec::new();
    loop {
      let request = Request::Object(*hash, bytes.len() as u64);
      let Some(part) = self.fetch_within(request, patience).await? else {
        return Ok(None);
      };
      let last = part.len() < OBJECT_PART;
      bytes.extend(part);
      if bytes.len() as u64 > most {
        return Err(NetError::Protocol(
          "the object is larger than it may be".into(),
        ));
      }
      if last {
        break;
      }
    }
    if blake3::hash(&bytes).as_bytes() != hash {
      return Err(NetError::HashMismatch);
    }
    Ok(Some(bytes))
  }

  async fn fetch_within(
    &self,
    request: Request,
    patience: Option<Duration>,
  ) -> Result<Option<Vec<u8>>, NetError> {
    match patience {
      None => self.fetch(request).await,
      Some(patience) => tokio::time::timeout(patience, self.fetch(request))
        .await
        .map_err(|_| NetError::Stream("the peer took too long to answer".into()))?,
    }
  }

  /// Fetches a shard. The caller checks it against the layout record.
  pub async fn shard(&self, id: ShardId) -> Result<Option<Vec<u8>>, NetError> {
    self.fetch(Request::Shard(id)).await
  }

  /// The shards of `content` the peer can serve. Fails when a part of the
  /// list takes longer than `patience`.
  pub async fn held(
    &self,
    content: &[u8; HASH_LEN],
    patience: Duration,
  ) -> Result<HeldShards, NetError> {
    let mut held = HeldShards::default();
    let mut from = 0;
    for _ in 0..MAX_HELD_PARTS {
      let request = Request::Held(*content, from);
      let Some(bytes) = self.fetch_within(request, Some(patience)).await? else {
        return Ok(held);
      };
      held.append(protocol::decode_held(&bytes, from)?);
      match held.next() {
        Some(next) => from = next,
        None => return Ok(held),
      }
    }
    Err(NetError::Protocol(
      "the list of held shards does not end".into(),
    ))
  }

  /// Fetches what the peer knows of a catalog. The catalog layer verifies it.
  pub async fn head(&self, catalog: &[u8; HASH_LEN]) -> Result<Option<Vec<u8>>, NetError> {
    self.fetch(Request::Head(*catalog)).await
  }
}
