//! A relay server of the Iroh release that Kimquy nodes use.
//!
//! The relay forwards end-to-end encrypted traffic between nodes that cannot
//! reach each other directly. It serves plain HTTP: a reverse proxy in front
//! of it terminates HTTPS for the URL that nodes name in `network.relays`.

use std::net::SocketAddr;

use iroh::RelayUrl;
use iroh_relay::server::{RelayConfig, RelayUrls, Server, ServerConfig};

use crate::NetError;

/// A running relay server.
pub struct RelayServer {
  server: Server,
}

impl RelayServer {
  /// Starts a relay that listens on `listen` and that nodes reach at `urls`.
  ///
  /// The URLs bind each client's handshake to this relay, so another relay
  /// cannot replay a handshake here.
  pub async fn start(listen: SocketAddr, urls: &[String]) -> Result<Self, NetError> {
    let urls = urls
      .iter()
      .map(|url| {
        url
          .parse::<RelayUrl>()
          .map_err(|e| NetError::Config(format!("relay URL {url}: {e}")))
      })
      .collect::<Result<Vec<_>, _>>()?;
    let urls = RelayUrls::new(urls).map_err(|e| NetError::Config(format!("relay URLs: {e}")))?;
    let mut relay = RelayConfig::new(listen);
    relay.relay_urls = Some(urls);
    // No QUIC address discovery and no metrics server: address discovery needs
    // the relay's own TLS on a UDP port, which a reverse proxy cannot forward,
    // and nodes learn their addresses from peers.
    let mut config = ServerConfig::default();
    config.relay = Some(relay);
    let server = Server::spawn(config)
      .await
      .map_err(|e| NetError::Relay(e.to_string()))?;
    Ok(Self { server })
  }

  /// The address the relay listens on.
  pub fn addr(&self) -> Option<SocketAddr> {
    self.server.http_addr()
  }

  /// Waits until the relay stops on its own, which only an error makes it do.
  pub async fn stopped(&mut self) -> NetError {
    match self.server.join().await {
      Ok(Ok(())) => NetError::Relay("it stopped".into()),
      Ok(Err(e)) => NetError::Relay(e.to_string()),
      Err(e) => NetError::Relay(e.to_string()),
    }
  }

  /// Stops the relay and waits for its connections to close.
  pub async fn stop(self) -> Result<(), NetError> {
    self
      .server
      .shutdown()
      .await
      .map_err(|e| NetError::Relay(e.to_string()))
  }
}
