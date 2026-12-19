//! Censorship-resistant transports for Kimquy.
//!
//! Runs existing pluggable transports (obfs4, Snowflake) as child processes
//! over the pluggable transport protocol, and gives Iroh's relay client a
//! local HTTP CONNECT proxy that reaches each relay through the bridge in
//! front of it over the transport's SOCKS5 interface. A custom Noise-based
//! Wire protocol is added only if those are blocked. See `docs/design.md`,
//! section 3.
//!
//! Do not implement cryptographic primitives here; compose reviewed crates
//! and programs only. Any custom protocol requires an independent audit
//! before it is recommended to users.

pub mod bridge;
pub mod proxy;
pub mod pt;
pub mod socks;

use std::io;
use std::path::Path;

pub use bridge::Bridge;
pub use proxy::ConnectProxy;
pub use pt::{ClientTransport, ServerTransport};

/// Errors from a transport.
#[derive(Debug, thiserror::Error)]
pub enum WireError {
  /// A bridge line is not valid.
  #[error("invalid bridge line: {0}")]
  Bridge(String),
  /// The transport program failed to start or broke the protocol.
  #[error("pluggable transport: {0}")]
  Transport(String),
  /// A SOCKS5 exchange failed.
  #[error("SOCKS5: {0}")]
  Socks(String),
  /// A network or process I/O error.
  #[error("I/O error: {0}")]
  Io(#[from] io::Error),
}

/// A running transport: the transport program and the CONNECT proxy in
/// front of it. Dropping it stops both.
pub struct Wire {
  _transport: ClientTransport,
  proxy: ConnectProxy,
}

impl Wire {
  /// Starts `command`, the program of the transport `name` (`obfs4`,
  /// `snowflake`), with its state under `state`, and a CONNECT proxy that
  /// reaches the relay of each bridge in `bridges` through it.
  pub async fn start(
    name: &str,
    command: &Path,
    state: &Path,
    bridges: Vec<Bridge>,
  ) -> Result<Self, WireError> {
    if let Some(other) = bridges.iter().find(|b| b.transport != name) {
      return Err(WireError::Bridge(format!(
        "bridge {} uses {}, not {name}",
        other.addr, other.transport
      )));
    }
    let transport = ClientTransport::launch(command, &[], name, state).await?;
    let proxy = ConnectProxy::start(transport.socks(), bridges).await?;
    Ok(Self {
      _transport: transport,
      proxy,
    })
  }

  /// The proxy URL for Iroh's relay client, such as `http://127.0.0.1:41234`.
  pub fn proxy_url(&self) -> String {
    format!("http://{}", self.proxy.addr())
  }
}
