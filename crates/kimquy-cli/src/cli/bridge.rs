//! The `bridge` command.

use std::net::{SocketAddr, ToSocketAddrs};
use std::path::Path;

use kimquy_wire::bridge::relay_endpoint;
use kimquy_wire::{Bridge, ServerTransport, WireError};

use super::args::BridgeArgs;
use super::stop_requested;

/// Folder under the store folder for the keys of bridges.
const BRIDGE_FOLDER: &str = "bridge";

pub fn bridge(store: &Path, args: BridgeArgs) -> Result<(), String> {
  super::logs(&args.log)?;
  let (relay_host, relay_port) = relay_endpoint(&args.relay)?;
  let relay = match args.relay_addr {
    Some(addr) => addr,
    None => resolve(&relay_host, relay_port)?,
  };
  let state = store.join(BRIDGE_FOLDER).join(&args.transport);
  let runtime = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
  runtime.block_on(async {
    let error = |e: WireError| e.to_string();
    let mut server = ServerTransport::launch(
      &args.command,
      &[],
      &args.transport,
      &state,
      args.listen,
      relay,
    )
    .await
    .map_err(error)?;
    let line = Bridge {
      transport: args.transport,
      addr: args.public,
      relay_host,
      relay_port,
      args: server.args().to_vec(),
    };
    tracing::info!("Readers name this bridge in network.bridges: {line}");
    tokio::select! {
      () = stop_requested() => Ok(()),
      status = server.exited() => {
        Err(format!("the transport program stopped: {}", status.map_err(error)?))
      }
    }
  })
}

fn resolve(host: &str, port: u16) -> Result<SocketAddr, String> {
  (host, port)
    .to_socket_addrs()
    .map_err(|e| format!("{host}: {e}"))?
    .next()
    .ok_or_else(|| format!("{host} has no address"))
}
