//! A local HTTP CONNECT proxy, the kind Iroh's relay client uses, that
//! opens tunnels to the operator's relays only: through the bridge in front
//! of each, or directly. Peers name relays of their own in their address
//! records, and a connection to one would show the node's address to
//! whoever runs it. The proxy listens on the loopback address only.

use std::collections::{HashMap, VecDeque};
use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

use crate::bridge::relay_endpoint;
use crate::{Bridge, WireError, socks};

/// Largest CONNECT request header.
const MAX_HEADER: usize = 8 * 1024;
/// How long a client may take to send its CONNECT request.
const HEADER_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a relay behind a bridge may stay silent before spares are opened.
const PATIENCE: Duration = Duration::from_secs(2);
/// The pause after a connection could not be taken.
const ACCEPT_AGAIN: Duration = Duration::from_millis(100);
/// Spare connections to one bridge.
const SPARES: usize = 3;
/// How long a spare waits to be used.
const SPARE_FOR: Duration = Duration::from_secs(60);

/// The relays a proxy opens tunnels to, and how it reaches them.
enum Relays {
  /// Through the SOCKS5 server of a transport, to the relay's bridge.
  Bridged(Bridged),
  /// Directly: the host and port of each relay.
  Direct(Vec<(String, u16)>),
}

type Spares = HashMap<(String, u16), VecDeque<TcpStream>>;

/// Bridges behind the SOCKS5 server of a transport. Snowflake takes a
/// connection at once and then looks for a volunteer who carries it, which
/// may last longer than Iroh waits for a relay. Spares go on looking while
/// Iroh gives up and asks again, so its next tunnel is the furthest along.
struct Bridged {
  socks: SocketAddr,
  bridges: Vec<Bridge>,
  /// Connections nothing was sent on yet, by the host and port of the relay
  /// they lead to, the oldest first.
  spares: Mutex<Spares>,
  /// Held while spares are opened, so silent tunnels do not open them twice.
  opening: tokio::sync::Mutex<()>,
}

impl Bridged {
  fn spares(&self) -> MutexGuard<'_, Spares> {
    self.spares.lock().unwrap_or_else(PoisonError::into_inner)
  }

  /// A connection to `bridge`: the oldest spare, or a new one.
  async fn connect(&self, bridge: &Bridge) -> Result<TcpStream, WireError> {
    let relay = (bridge.relay_host.clone(), bridge.relay_port);
    let spare = self.spares().get_mut(&relay).and_then(|spares| {
      // Nothing was sent, so anything there is to read means it closed.
      let open = |spare: &TcpStream| {
        let read = spare.try_read(&mut [0; 1]);
        read.is_err_and(|e| e.kind() == ErrorKind::WouldBlock)
      };
      std::iter::from_fn(|| spares.pop_front()).find(open)
    });
    match spare {
      Some(stream) => Ok(stream),
      None => socks::connect(self.socks, bridge.addr, &bridge.args).await,
    }
  }

  /// Opens spares to the bridge of `host:port` up to [`SPARES`], and closes
  /// those that nobody used in time.
  async fn open_spares(&self, host: &str, port: u16) {
    let Some(bridge) = self.bridges.iter().find(|b| b.leads_to(host, port)) else {
      return;
    };
    let relay = (bridge.relay_host.clone(), bridge.relay_port);
    let opening = self.opening.lock().await;
    let open = self.spares().get(&relay).map_or(0, VecDeque::len);
    let mut opened = Vec::new();
    for _ in open..SPARES {
      let Ok(stream) = socks::connect(self.socks, bridge.addr, &bridge.args).await else {
        break;
      };
      opened.extend(stream.local_addr());
      let mut spares = self.spares();
      spares.entry(relay.clone()).or_default().push_back(stream);
    }
    drop(opening);
    if opened.is_empty() {
      return;
    }
    tokio::time::sleep(SPARE_FOR).await;
    if let Some(spares) = self.spares().get_mut(&relay) {
      spares.retain(|spare| spare.local_addr().is_ok_and(|addr| !opened.contains(&addr)));
    }
  }
}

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
    Self::serve(Relays::Bridged(Bridged {
      socks,
      bridges,
      spares: Mutex::default(),
      opening: tokio::sync::Mutex::default(),
    }))
    .await
  }

  /// Listens on a loopback port and tunnels each CONNECT to one of the
  /// relays `urls` straight to it.
  pub async fn direct(urls: &[String]) -> Result<Self, WireError> {
    let relays = urls
      .iter()
      .map(|url| relay_endpoint(url).map_err(WireError::Transport))
      .collect::<Result<_, _>>()?;
    Self::serve(Relays::Direct(relays)).await
  }

  async fn serve(relays: Relays) -> Result<Self, WireError> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let addr = listener.local_addr()?;
    let relays = Arc::new(relays);
    let task = tokio::spawn(async move {
      loop {
        let Ok((stream, _)) = listener.accept().await else {
          // Such as while the process has no file descriptor left.
          tokio::time::sleep(ACCEPT_AGAIN).await;
          continue;
        };
        let relays = Arc::clone(&relays);
        tokio::spawn(async move {
          let _ = tunnel(stream, &relays).await;
        });
      }
    });
    Ok(Self { addr, task })
  }

  /// The address the proxy listens on.
  pub fn addr(&self) -> SocketAddr {
    self.addr
  }

  /// The proxy URL for Iroh's relay client, such as `http://127.0.0.1:41234`.
  pub fn url(&self) -> String {
    format!("http://{}", self.addr)
  }
}

/// What a client asks the proxy for.
struct Ask {
  host: String,
  port: u16,
  /// For a plain HTTP request, the header to send the relay; a CONNECT
  /// opens a tunnel and has none.
  forward: Option<String>,
}

/// Reads one request: a CONNECT to `host:port`, or a plain request for an
/// `http://` URL, which is how clients reach relays without TLS.
async fn read_ask(stream: &mut TcpStream) -> Result<Ask, WireError> {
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
  let malformed = || WireError::Transport("malformed proxy request".into());
  let (first, rest) = text.split_once("\r\n").ok_or_else(malformed)?;
  let mut words = first.split_whitespace();
  let (Some(method), Some(target)) = (words.next(), words.next()) else {
    return Err(malformed());
  };
  if method == "CONNECT" {
    let (host, port) = target.rsplit_once(':').ok_or_else(malformed)?;
    return Ok(Ask {
      host: host.trim_matches(['[', ']']).to_string(),
      port: port.parse().map_err(|_| malformed())?,
      forward: None,
    });
  }
  let (host, port) = relay_endpoint(target).map_err(WireError::Transport)?;
  let after_scheme = target.split_once("://").ok_or_else(malformed)?.1;
  let path = after_scheme.find('/').map_or("/", |at| &after_scheme[at..]);
  // One request per connection, so each is checked against the relays.
  let headers: String = rest
    .lines()
    .filter(|line| !line.is_empty())
    .filter(|line| {
      let name = line.split(':').next().unwrap_or_default();
      !name.eq_ignore_ascii_case("connection") && !name.eq_ignore_ascii_case("proxy-connection")
    })
    .map(|line| format!("{line}\r\n"))
    .collect();
  Ok(Ask {
    host,
    port,
    forward: Some(format!(
      "{method} {path} HTTP/1.1\r\n{headers}Connection: close\r\n\r\n"
    )),
  })
}

/// Connects to the relay at `host:port`; `None` when the operator did not
/// name it.
async fn reach(relays: &Relays, host: &str, port: u16) -> Option<Result<TcpStream, WireError>> {
  match relays {
    Relays::Bridged(bridged) => {
      let mut bridges = bridged.bridges.iter();
      let bridge = bridges.find(|b| b.leads_to(host, port))?;
      Some(bridged.connect(bridge).await)
    }
    Relays::Direct(relays) => {
      let host = host.trim_end_matches('.').to_ascii_lowercase();
      let relay = relays.iter().find(|(h, p)| *h == host && *p == port)?;
      let connected = TcpStream::connect((relay.0.as_str(), relay.1)).await;
      Some(connected.map_err(WireError::from))
    }
  }
}

async fn tunnel(mut client: TcpStream, relays: &Arc<Relays>) -> Result<(), WireError> {
  let ask = tokio::time::timeout(HEADER_TIMEOUT, read_ask(&mut client))
    .await
    .map_err(|_| WireError::Transport("the request came too slowly".into()))??;
  let Some(reached) = reach(relays, &ask.host, ask.port).await else {
    client
      .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
      .await?;
    return Ok(());
  };
  let mut upstream = match reached {
    Ok(stream) => stream,
    Err(e) => {
      client
        .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
        .await?;
      return Err(e);
    }
  };
  match ask.forward {
    Some(header) => upstream.write_all(header.as_bytes()).await?,
    None => {
      client
        .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
        .await?;
    }
  }
  let silent = {
    let relays = Arc::clone(relays);
    async move {
      tokio::time::sleep(PATIENCE).await;
      tokio::spawn(async move {
        if let Relays::Bridged(bridged) = &*relays {
          bridged.open_spares(&ask.host, ask.port).await;
        }
      });
    }
  };
  carry(client, upstream, silent).await?;
  Ok(())
}

/// Copies bytes both ways until both sides are done, and runs `silent` until
/// the first byte of `upstream` comes.
async fn carry(
  mut client: TcpStream,
  mut upstream: TcpStream,
  silent: impl Future<Output = ()>,
) -> std::io::Result<()> {
  let (mut from_client, mut to_client) = client.split();
  let (mut from_upstream, mut to_upstream) = upstream.split();
  let up = async {
    tokio::io::copy(&mut from_client, &mut to_upstream).await?;
    to_upstream.shutdown().await
  };
  let down = async {
    {
      let mut first = [0; 1];
      let answered = from_upstream.peek(&mut first);
      tokio::pin!(answered, silent);
      tokio::select! {
        answer = &mut answered => answer?,
        () = &mut silent => answered.await?,
      };
    }
    tokio::io::copy(&mut from_upstream, &mut to_client).await?;
    to_client.shutdown().await
  };
  tokio::try_join!(up, down)?;
  Ok(())
}
