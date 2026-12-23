//! Networking for Kimquy.
//!
//! Iroh endpoints with Kimquy's own relays, a Kademlia DHT over Iroh
//! connections ([`dht`]), and the fetch protocol that moves objects, shards
//! and catalog heads between nodes. What a node serves comes
//! from a [`Provider`], which decides what it may share (subscriptions,
//! blocklists, license rules); the network layer moves bytes and checks
//! object hashes. See `docs/network.md`.

pub mod audit;
mod bans;
pub mod bootstrap;
mod budget;
mod config;
pub mod dht;
mod exchange;
mod handler;
mod limits;
mod network;
mod peer;
pub mod profile;
mod protocol;
mod provider;
pub mod ratings;
#[cfg(feature = "relay")]
pub mod relay;
pub mod work;

use std::fmt;

use kimquy_content::cbor::CborError;

pub use config::{AddressMode, DEFAULT_DHT_PER_RANGE, NetConfig};
pub use iroh::EndpointAddr as PeerAddr;
/// The TLS cryptography of a node's connections, for other TLS clients of the
/// same program.
pub use iroh::tls::default_provider as tls_crypto_provider;
pub use limits::ServeLimits;
pub use network::Network;
pub use peer::{MAX_SMALL_OBJECT, Peer, Route};
pub use protocol::{FETCH_ALPN, OBJECT_PART, Request, decode_held, encode_held};
pub use provider::{Provider, ServedShard};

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
  /// The relay server could not start, or stopped.
  #[error("relay server: {0}")]
  Relay(String),
}

impl From<CborError> for NetError {
  fn from(e: CborError) -> Self {
    Self::Protocol(e.0)
  }
}

pub(crate) fn stream_error(e: impl fmt::Display) -> NetError {
  NetError::Stream(e.to_string())
}
