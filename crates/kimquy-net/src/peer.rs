//! [`Peer`]: a connection to one peer, and the [`Route`] it takes.

use iroh::endpoint::Connection;
use kimquy_content::HASH_LEN;
use kimquy_erasure::ShardId;

use crate::exchange::exchange;
use crate::{NetError, Request, protocol};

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
