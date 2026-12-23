//! The control channel: how commands reach a running node.
//!
//! A running node listens on a loopback TCP port and writes the port and a
//! random cookie to [`CONTROL_FILE`] in the store folder, readable by its
//! owner only. A command reads that file, connects, and sends one request
//! with the cookie, so only a user who can read the store folder's secrets
//! can change what the node publishes. Each frame is a 4-byte big-endian
//! length and a deterministic CBOR map.

use std::fs;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Notify;
use tokio::task::JoinSet;

use crate::mount::Mounts;
use crate::ownership::write_secret;
use crate::{Node, NodeConfig, NodeError, Reply, Request};

mod arrivals;
mod codec;
mod folders;
mod transfers;

use codec::{
  COOKIE_LEN, decode_reply, decode_request, encode_reply, encode_request, frame, frame_length,
  invalid,
};

/// File in the store folder that names a running node's control port and
/// cookie.
pub const CONTROL_FILE: &str = "control";

/// How long a connection may take to send its request.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// A running node's end of the control channel. Dropping it removes the
/// control file.
pub(crate) struct ControlServer {
  listener: tokio::net::TcpListener,
  cookie: blake3::Hash,
  file: PathBuf,
}

impl ControlServer {
  /// Listens on a loopback port and writes the control file in `folder`.
  pub(crate) async fn open(folder: &Path) -> Result<Self, NodeError> {
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let port = listener.local_addr()?.port();
    let cookie = iroh::SecretKey::generate().to_bytes();
    let file = folder.join(CONTROL_FILE);
    // A file left by a node that stopped without cleaning up names a dead port.
    match fs::remove_file(&file) {
      Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
      _ => {}
    }
    write_secret(&file, format!("{port} {}\n", hex(&cookie)).as_bytes())?;
    Ok(Self {
      listener,
      cookie: blake3::hash(&cookie),
      file,
    })
  }

  /// Answers requests for `node` until `stop` is notified, then ends every
  /// open connection before it returns. Each change applied wakes `changed`.
  pub(crate) async fn serve(
    self,
    node: Arc<Node>,
    changed: Arc<Notify>,
    stop: Arc<Notify>,
    mounts: Arc<Mounts>,
  ) {
    let mut connections = JoinSet::new();
    loop {
      tokio::select! {
        accepted = self.listener.accept() => {
          if let Ok((stream, _)) = accepted {
            connections.spawn(answer(stream, self.cookie, Arc::clone(&node), Arc::clone(&changed), Arc::clone(&mounts)));
          }
        }
        Some(_) = connections.join_next() => {}
        () = stop.notified() => break,
      }
    }
    connections.shutdown().await;
  }
}

impl Drop for ControlServer {
  fn drop(&mut self) {
    let _ = fs::remove_file(&self.file);
  }
}

async fn answer(
  mut stream: tokio::net::TcpStream,
  cookie: blake3::Hash,
  node: Arc<Node>,
  changed: Arc<Notify>,
  mounts: Arc<Mounts>,
) {
  let read = async {
    let mut length = [0; 4];
    stream.read_exact(&mut length).await?;
    let mut bytes = vec![0; frame_length(length)?];
    stream.read_exact(&mut bytes).await?;
    io::Result::Ok(bytes)
  };
  let Ok(Ok(bytes)) = tokio::time::timeout(REQUEST_TIMEOUT, read).await else {
    return;
  };
  let decoded = decode_request(&bytes, &cookie);
  let changes = decoded.as_ref().is_ok_and(Request::changes);
  let reply = match decoded {
    Ok(Request::Read { content, out }) => node
      .read(content, &out)
      .await
      .map(Reply::Read)
      .map_err(|e| e.to_string()),
    Ok(Request::Mount { folder }) => {
      let node = Arc::clone(&node);
      tokio::task::spawn_blocking(move || mounts.add(&node, &folder))
        .await
        .map_err(|e| e.to_string())
        .and_then(|mounted| mounted.map_err(|e| e.to_string()))
        .map(|()| Reply::Mounted)
    }
    Ok(Request::Unmount { folder }) => tokio::task::spawn_blocking(move || mounts.remove(&folder))
      .await
      .map_err(|e| e.to_string())
      .and_then(|unmounted| unmounted.map_err(|e| e.to_string()))
      .map(|()| Reply::Mounted),
    Ok(Request::Reload { config }) => {
      let loaded = tokio::task::spawn_blocking(move || NodeConfig::load(&config))
        .await
        .map_err(|e| e.to_string());
      match loaded {
        Ok(Ok(config)) => node
          .reload(config)
          .await
          .map(Reply::Reloaded)
          .map_err(|e| e.to_string()),
        Ok(Err(e)) => Err(e.to_string()),
        Err(e) => Err(e),
      }
    }
    Ok(Request::Restart) => {
      node.restart.notify_one();
      Ok(Reply::Restarting)
    }
    Ok(Request::Needs) => node
      .needs()
      .await
      .map(Reply::Needs)
      .map_err(|e| e.to_string()),
    Ok(Request::Overview) => tokio::task::spawn_blocking(move || node.overview())
      .await
      .map_err(|e| e.to_string())
      .and_then(|overview| overview.map_err(|e| e.to_string()))
      .map(Reply::Overview),
    Ok(Request::Names) => node
      .names()
      .await
      .map(Reply::Names)
      .map_err(|e| e.to_string()),
    Ok(Request::Seeds) => node
      .seeds()
      .await
      .map(Reply::Seeds)
      .map_err(|e| e.to_string()),
    Ok(Request::NetworkMap) => Ok(Reply::NetworkMap(node.network_map().await)),
    Ok(Request::FileTransfers { with }) => {
      tokio::task::spawn_blocking(move || node.file_transfers(with))
        .await
        .map_err(|e| e.to_string())
        .and_then(|transfers| transfers.map_err(|e| e.to_string()))
        .map(Reply::FileTransfers)
    }
    Ok(Request::FileTransfer { content, flow }) => {
      tokio::task::spawn_blocking(move || node.file_transfer(content, flow))
        .await
        .map_err(|e| e.to_string())
        .and_then(|transfer| transfer.map_err(|e| e.to_string()))
        .map(Reply::FileTransfer)
    }
    Ok(Request::Status { catalog }) => node
      .status(catalog)
      .await
      .map(Reply::Status)
      .map_err(|e| e.to_string()),
    Ok(request) => match tokio::task::spawn_blocking({
      let commands = node.commands();
      let node = Arc::clone(&node);
      move || {
        let publishes = match &request {
          Request::Publish { catalog, .. } | Request::PublishArrived { catalog, .. } => {
            Some(*catalog)
          }
          _ => None,
        };
        let reply = commands.apply(request)?;
        if let Some(catalog) = publishes {
          node.published_file(catalog);
        }
        Ok::<_, NodeError>(reply)
      }
    })
    .await
    {
      Ok(Ok(reply)) => {
        // The change reaches the network with the next round, which begins
        // at once; looking at files needs none.
        if changes {
          changed.notify_one();
        }
        Ok(reply)
      }
      Ok(Err(e)) => Err(e.to_string()),
      Err(e) => Err(e.to_string()),
    },
    Err(e) => Err(e.to_string()),
  };
  if let Ok(bytes) = encode_reply(&reply)
    && let Ok(framed) = frame(&bytes)
  {
    let _ = stream.write_all(&framed).await;
  }
}

/// A command's end of the control channel to the node running on a store
/// folder.
pub struct ControlClient {
  stream: TcpStream,
  cookie: [u8; COOKIE_LEN],
}

impl ControlClient {
  /// Connects to the node running on the store folder `folder`. Returns
  /// `None` when no node runs there, so the command can open the store
  /// itself.
  pub fn connect(folder: &Path) -> Result<Option<Self>, NodeError> {
    let text = match fs::read_to_string(folder.join(CONTROL_FILE)) {
      Ok(text) => text,
      Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
      Err(e) => return Err(e.into()),
    };
    let unreadable = || invalid(format!("{} is not a control file", CONTROL_FILE));
    let (port, cookie) = text.trim().split_once(' ').ok_or_else(unreadable)?;
    let port: u16 = port.parse().map_err(|_| unreadable())?;
    let cookie: [u8; COOKIE_LEN] = kimquy_content::read_hex(cookie).ok_or_else(unreadable)?;
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
      Ok(stream) => Ok(Some(Self { stream, cookie })),
      // The control file of a node that stopped without cleaning up.
      Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => Ok(None),
      Err(e) => Err(e.into()),
    }
  }

  /// Sends `request` and waits for the node to apply it.
  pub fn send(mut self, request: &Request) -> Result<Reply, NodeError> {
    let framed = frame(&encode_request(&self.cookie, request)?)?;
    self.stream.write_all(&framed)?;
    let mut length = [0; 4];
    self.stream.read_exact(&mut length)?;
    let mut bytes = vec![0; frame_length(length)?];
    self.stream.read_exact(&mut bytes)?;
    decode_reply(&bytes)
  }
}

fn hex(bytes: &[u8]) -> String {
  bytes.iter().map(|b| format!("{b:02x}")).collect()
}
