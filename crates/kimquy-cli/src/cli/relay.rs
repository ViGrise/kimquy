//! The `relay` command.

use kimquy_net::relay::RelayServer;

use super::args::RelayArgs;
use super::stop_requested;

pub fn relay(args: RelayArgs) -> Result<(), String> {
  super::logs(&args.log)?;
  let runtime = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
  runtime.block_on(async {
    let mut server = RelayServer::start(args.listen, &args.urls)
      .await
      .map_err(|e| e.to_string())?;
    let listen = server.addr().unwrap_or(args.listen);
    tracing::info!(
      "Serving the relay {} on http://{listen}",
      args.urls.join(" ")
    );
    tokio::select! {
      () = stop_requested() => server.stop().await.map_err(|e| e.to_string()),
      error = server.stopped() => Err(error.to_string()),
    }
  })
}
