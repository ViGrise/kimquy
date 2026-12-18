//! A local HTTP CONNECT proxy, the kind Iroh's relay client uses, that
//! reaches each relay through the bridge in front of it. It listens on the
//! loopback address only and opens tunnels only to relays that a bridge
//! leads to, so it is no open proxy.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

use crate::{Bridge, WireError, socks};

/// Largest CONNECT request header.
const MAX_HEADER: usize = 8 * 1024;
/// How long a client may take to send its CONNECT request.
const HEADER_TIMEOUT: Duration = Duration::from_secs(10);

/// A running CONNECT proxy. Dropping it stops it.
pub struct ConnectProxy {
  addr: SocketAddr,
  task: JoinHandle<()>,
}

impl Drop for ConnectProxy {
  fn drop(&mut self) {
    self.task.abort();
  }
}

impl ConnectProxy {
  /// Listens on a loopback port and tunnels each CONNECT to a relay through
  /// the SOCKS5 server `socks` to the relay's bridge.
  pub async fn start(socks: SocketAddr, bridges: Vec<Bridge>) -> Result<Self, WireError> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let addr = listener.local_addr()?;
    let bridges = Arc::new(bridges);
    let task = tokio::spawn(async move {
      while let Ok((stream, _)) = listener.accept().await {
        let bridges = Arc::clone(&bridges);
        tokio::spawn(async move {
          let _ = tunnel(stream, socks, &bridges).await;
        });
      }
    });
    Ok(Self { addr, task })
  }

  /// The address the proxy listens on.
  pub fn addr(&self) -> SocketAddr {
    self.addr
  }
}

/// Reads the CONNECT target, `host:port`.
async fn read_target(stream: &mut TcpStream) -> Result<(String, u16), WireError> {
  let mut header = Vec::new();
  let mut byte = [0; 1];
  while !header.ends_with(b"\r\n\r\n") {
    if header.len() >= MAX_HEADER {
      return Err(WireError::Transport("request header too large".into()));
    }
    stream.read_exact(&mut byte).await?;
    header.push(byte[0]);
  }
  let text = String::from_utf8_lossy(&header);
  let mut words = text.split_whitespace();
  let (Some("CONNECT"), Some(target)) = (words.next(), words.next()) else {
    return Err(WireError::Transport(
      "only CONNECT requests are served".into(),
    ));
  };
  let (host, port) = target
    .rsplit_once(':')
    .ok_or_else(|| WireError::Transport("the target has no port".into()))?;
  let port = port
    .parse()
    .map_err(|_| WireError::Transport("invalid target port".into()))?;
  Ok((host.trim_matches(['[', ']']).to_string(), port))
}

async fn tunnel(
  mut client: TcpStream,
  socks: SocketAddr,
  bridges: &[Bridge],
) -> Result<(), WireError> {
  let (host, port) = tokio::time::timeout(HEADER_TIMEOUT, read_target(&mut client))
    .await
    .map_err(|_| WireError::Transport("the request came too slowly".into()))??;
  let Some(bridge) = bridges.iter().find(|b| b.leads_to(&host, port)) else {
    client
      .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
      .await?;
    return Ok(());
  };
  let mut upstream = match socks::connect(socks, bridge.addr, &bridge.args).await {
    Ok(stream) => stream,
    Err(e) => {
      client
        .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
        .await?;
      return Err(e);
    }
  };
  client
    .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
    .await?;
  tokio::io::copy_bidirectional(&mut client, &mut upstream).await?;
  Ok(())
}
