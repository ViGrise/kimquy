//! The CONNECT proxy tunnels through a SOCKS5 transport to the bridge of a
//! relay only, a managed transport program is started and read, and two
//! Iroh nodes reach each other through a relay over the proxy.

use std::error::Error;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use iroh::tls::CaTlsConfig;
use kimquy_net::{AddressMode, DEFAULT_DHT_PER_RANGE, NetConfig, Network};
use kimquy_wire::{Bridge, ClientTransport, ConnectProxy, ServerTransport};
use nothing::Nothing;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

type TestResult = Result<(), Box<dyn Error>>;

/// A SOCKS5 server standing in for a transport: it records the arguments
/// passed as username and password, and connects to the target directly.
async fn fake_transport() -> Result<(SocketAddr, Arc<Mutex<Vec<String>>>), Box<dyn Error>> {
  let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
  let addr = listener.local_addr()?;
  let seen = Arc::new(Mutex::new(Vec::new()));
  let record = Arc::clone(&seen);
  tokio::spawn(async move {
    while let Ok((mut client, _)) = listener.accept().await {
      let record = Arc::clone(&record);
      tokio::spawn(async move {
        let result: io::Result<()> = async {
          let mut greeting = [0; 3];
          client.read_exact(&mut greeting).await?;
          client.write_all(&[5, greeting[2]]).await?;
          let mut args = String::new();
          if greeting[2] == 2 {
            let mut head = [0; 2];
            client.read_exact(&mut head).await?;
            let mut user = vec![0; usize::from(head[1])];
            client.read_exact(&mut user).await?;
            let mut pass = vec![0; usize::from(client.read_u8().await?)];
            client.read_exact(&mut pass).await?;
            args = String::from_utf8_lossy(&user).into_owned();
            if pass != [0] {
              args.push_str(&String::from_utf8_lossy(&pass));
            }
            client.write_all(&[1, 0]).await?;
          }
          let mut request = [0; 4];
          client.read_exact(&mut request).await?;
          let mut ip = [0; 4];
          client.read_exact(&mut ip).await?;
          let port = client.read_u16().await?;
          record
            .lock()
            .map_err(|_| io::Error::other("lock"))?
            .push(args);
          let mut upstream = TcpStream::connect((Ipv4Addr::from(ip), port)).await?;
          client.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
          tokio::io::copy_bidirectional(&mut client, &mut upstream).await?;
          Ok(())
        }
        .await;
        let _ = result;
      });
    }
  });
  Ok((addr, seen))
}

/// A server standing in for a relay: it sends back what it gets.
async fn echo() -> Result<SocketAddr, Box<dyn Error>> {
  let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
  let addr = listener.local_addr()?;
  tokio::spawn(async move {
    while let Ok((mut stream, _)) = listener.accept().await {
      tokio::spawn(async move {
        let (mut read, mut write) = stream.split();
        let _ = tokio::io::copy(&mut read, &mut write).await;
      });
    }
  });
  Ok(addr)
}

async fn request(proxy: SocketAddr, target: &str) -> Result<(TcpStream, String), Box<dyn Error>> {
  let mut stream = TcpStream::connect(proxy).await?;
  stream
    .write_all(format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n").as_bytes())
    .await?;
  let mut head = Vec::new();
  while !head.ends_with(b"\r\n\r\n") {
    head.push(stream.read_u8().await?);
  }
  Ok((stream, String::from_utf8(head)?))
}

#[tokio::test]
async fn the_proxy_tunnels_only_to_relays_behind_a_bridge() -> TestResult {
  let echo_addr = echo().await?;
  let (socks, seen) = fake_transport().await?;
  let bridge: Bridge =
    format!("obfs4 {echo_addr} https://relay.example.org cert=a;b iat-mode=0").parse()?;
  let proxy = ConnectProxy::start(socks, vec![bridge]).await?;

  let (mut tunnel, head) = request(proxy.addr(), "relay.example.org:443").await?;
  assert!(head.starts_with("HTTP/1.1 200"), "{head}");
  tunnel.write_all(b"ping").await?;
  let mut back = [0; 4];
  tunnel.read_exact(&mut back).await?;
  assert_eq!(&back, b"ping");
  assert_eq!(
    seen.lock().map_err(|_| "lock")?.as_slice(),
    ["cert=a\\;b;iat-mode=0"]
  );

  let (_, refused) = request(proxy.addr(), "elsewhere.example.org:443").await?;
  assert!(refused.starts_with("HTTP/1.1 403"), "{refused}");
  Ok(())
}

#[tokio::test]
async fn without_a_transport_the_proxy_reaches_the_named_relays_alone() -> TestResult {
  let (relay, other) = (echo().await?, echo().await?);
  let proxy = ConnectProxy::direct(&[format!("http://{relay}")]).await?;
  let (mut tunnel, head) = request(proxy.addr(), &relay.to_string()).await?;
  assert!(head.starts_with("HTTP/1.1 200"), "{head}");
  tunnel.write_all(b"ping").await?;
  let mut back = [0; 4];
  tunnel.read_exact(&mut back).await?;
  assert_eq!(&back, b"ping");
  let (_, refused) = request(proxy.addr(), &other.to_string()).await?;
  assert!(refused.starts_with("HTTP/1.1 403"), "{refused}");

  // Iroh measures a relay without TLS with plain requests, which the stand-in
  // relay sends back as they reached it.
  let plain = async |target: SocketAddr| -> Result<String, Box<dyn Error>> {
    let mut stream = TcpStream::connect(proxy.addr()).await?;
    let ask = format!("GET http://{target}/ping HTTP/1.1\r\nHost: {target}\r\n\r\n");
    stream.write_all(ask.as_bytes()).await?;
    let mut answer = vec![0; 4096];
    let read = stream.read(&mut answer).await?;
    Ok(String::from_utf8_lossy(&answer[..read]).into_owned())
  };
  let reached = plain(relay).await?;
  assert!(reached.starts_with("GET /ping HTTP/1.1\r\n"), "{reached}");
  let refused = plain(other).await?;
  assert!(refused.starts_with("HTTP/1.1 403"), "{refused}");
  Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn a_managed_transport_reports_its_socks_address() -> TestResult {
  let state = tempfile::tempdir()?;
  let script = "[ \"$TOR_PT_CLIENT_TRANSPORTS\" = obfs4 ] && [ \"$TOR_PT_MANAGED_TRANSPORT_VER\" = 1 ] \
    && [ -n \"$TOR_PT_STATE_LOCATION\" ] || { echo ENV-ERROR missing; exit 1; }; \
    echo VERSION 1; echo 'LOG SEVERITY=notice MESSAGE=ready'; \
    echo CMETHOD obfs4 socks5 127.0.0.1:5555; echo CMETHODS DONE; cat >/dev/null";
  let sh = std::path::Path::new("/bin/sh");
  let transport = ClientTransport::launch(sh, &["-c", script], "obfs4", state.path()).await?;
  assert_eq!(transport.socks(), SocketAddr::from(([127, 0, 0, 1], 5555)));
  let refused = ClientTransport::launch(sh, &["-c", script], "snowflake", state.path()).await;
  assert!(refused.is_err());
  Ok(())
}

/// Runs both ends of a bridge with the real obfs4 program, named by
/// `KIMQUY_LYREBIRD`.
#[tokio::test]
#[ignore = "needs lyrebird, named by KIMQUY_LYREBIRD"]
async fn lyrebird_carries_a_tunnel_through_a_bridge_that_keeps_its_keys() -> TestResult {
  let lyrebird = std::path::PathBuf::from(std::env::var("KIMQUY_LYREBIRD")?);
  let relay = echo().await?;
  let state = tempfile::tempdir()?;
  let (server_state, client_state) = (state.path().join("server"), state.path().join("client"));
  let any = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
  let launch = || ServerTransport::launch(&lyrebird, &[], "obfs4", &server_state, any, relay);
  let first = launch().await?;
  let args = first.args().to_vec();
  drop(first);
  let server = launch().await?;
  assert_eq!(server.args(), args, "a restarted bridge keeps its line");

  let bridge = Bridge {
    transport: "obfs4".into(),
    addr: server.listening(),
    relay_host: "relay.example.org".into(),
    relay_port: 443,
    args,
  };
  let client = ClientTransport::launch(&lyrebird, &[], "obfs4", &client_state).await?;
  let proxy = ConnectProxy::start(client.socks(), vec![bridge]).await?;
  let (mut tunnel, head) = request(proxy.addr(), "relay.example.org:443").await?;
  assert!(head.starts_with("HTTP/1.1 200"), "{head}");
  let sent = vec![7; 100_000];
  let (mut read, mut write) = tunnel.split();
  let mut back = vec![0; sent.len()];
  let (wrote, got) = tokio::join!(write.write_all(&sent), read.read_exact(&mut back));
  wrote?;
  got?;
  assert!(back == sent);
  Ok(())
}

fn relay_only(seed: u8, relay: &str, proxy: Option<String>) -> NetConfig {
  NetConfig {
    secret_key: [seed; 32],
    address: AddressMode::RelayOnly,
    relays: vec![relay.to_string()],
    bind: None,
    pow_nonce: None,
    dht_per_range: DEFAULT_DHT_PER_RANGE,
    seeds: vec![],
    proxy,
    serve: Default::default(),
  }
}

#[tokio::test]
async fn nodes_reach_each_other_through_a_relay_over_the_transport() -> TestResult {
  let (_map, relay_url, _relay) = iroh::test_utils::run_relay_server().await?;
  let relay = relay_url.to_string();
  let relay_addr: SocketAddr = relay
    .trim_start_matches("https://")
    .trim_end_matches('/')
    .parse()?;
  let (socks, seen) = fake_transport().await?;
  let bridge: Bridge = format!("obfs4 {relay_addr} {relay} cert=x").parse()?;
  let proxy = ConnectProxy::start(socks, vec![bridge]).await?;

  let bind = |config: NetConfig| async move {
    let builder = config
      .endpoint_builder()?
      .ca_tls_config(CaTlsConfig::insecure_skip_verify());
    Network::bind_with(&config, builder, Arc::new(Nothing)).await
  };
  let server = bind(relay_only(31, &relay, None)).await?;
  let client = bind(relay_only(
    32,
    &relay,
    Some(format!("http://{}", proxy.addr())),
  ))
  .await?;
  server.online().await;
  client.online().await;
  let peer = client.connect(server.addr()).await?;
  assert_eq!(peer.object(&[0; 32]).await?, None);
  assert!(
    !seen.lock().map_err(|_| "lock")?.is_empty(),
    "the relay connection went through the transport"
  );
  client.shutdown().await?;
  server.shutdown().await?;
  Ok(())
}

mod nothing {
  //! A provider that holds nothing.

  use std::io;

  use kimquy_net::Provider;

  pub struct Nothing;

  impl Provider for Nothing {
    fn object(&self, _: &[u8; 32]) -> io::Result<Option<Vec<u8>>> {
      Ok(None)
    }

    fn shard(&self, _: kimquy_erasure::ShardId) -> io::Result<Option<Vec<u8>>> {
      Ok(None)
    }

    fn head(&self, _: &[u8; 32]) -> io::Result<Option<Vec<u8>>> {
      Ok(None)
    }

    fn merge_head(&self, _: &[u8; 32], _: Option<&[u8]>, _: &[u8]) -> io::Result<Option<Vec<u8>>> {
      Ok(None)
    }
  }
}
