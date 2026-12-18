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

use ciborium::Value;
use kimquy_catalog::{CatalogId, License, PublisherParams, RemovalReason, SourceRef};
use kimquy_content::ContentId;
use kimquy_content::cbor::{Fields, MapBuilder, canonical_bytes, decode_canonical};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Notify;
use tokio::task::JoinSet;

use crate::locate::Location;
use crate::publish::write_secret;
use crate::{
  CatalogStatus, FileInfo, FileStatus, HolderStanding, HolderStatus, Imported, Node, NodeError,
  ReadReport, Reply, Request,
};

/// File in the store folder that names a running node's control port and
/// cookie.
pub const CONTROL_FILE: &str = "control";

/// Version of the control protocol, sent with every request.
const VERSION: u64 = 1;
const MAX_FRAME: u32 = 1 << 20;
const COOKIE_LEN: usize = 32;
/// How long a connection may take to send its request.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

fn invalid(message: impl Into<String>) -> NodeError {
  NodeError::Control(message.into())
}

fn path_text(path: &Path) -> Result<&str, NodeError> {
  path
    .to_str()
    .ok_or_else(|| invalid(format!("{} is not valid UTF-8", path.display())))
}

/// Paths in a request are read and written by the node, whose working folder
/// differs from the command's, so only absolute paths are accepted.
fn absolute(text: String) -> Result<PathBuf, NodeError> {
  let path = PathBuf::from(text);
  if !path.is_absolute() {
    return Err(invalid(format!(
      "{} is not an absolute path",
      path.display()
    )));
  }
  Ok(path)
}

fn encode_request(cookie: &[u8; COOKIE_LEN], request: &Request) -> Result<Vec<u8>, NodeError> {
  let map = MapBuilder::new().uint("v", VERSION).bytes("cookie", cookie);
  let map = match request {
    Request::CreateCatalog {
      name,
      contact,
      defaults,
      recovery_out,
    } => map
      .text("op", "create-catalog")
      .text("name", name)
      .text("contact", contact)
      .value("defaults", defaults.encode()?)
      .text("recovery_out", path_text(recovery_out)?),
    Request::Publish {
      catalog,
      file,
      info,
    } => map
      .text("op", "publish")
      .bytes("catalog", &catalog.0)
      .text("file", path_text(file)?)
      .text("path", &info.path)
      .text("title", &info.title)
      .opt("media_type", info.media_type.clone().map(Value::Text))
      .value(
        "sources",
        Value::Array(
          info
            .sources
            .iter()
            .map(|s| {
              Value::Array(vec![
                Value::Text(s.scheme.clone()),
                Value::Text(s.id.clone()),
              ])
            })
            .collect(),
        ),
      )
      .value("license", info.license.encode(info.attribution.as_deref())?),
    Request::Read { content, out } => map
      .text("op", "read")
      .bytes("content", &content.0)
      .text("out", path_text(out)?),
    Request::Import { folder } => map.text("op", "import").text("folder", path_text(folder)?),
    Request::Status { catalog } => map.text("op", "status").bytes("catalog", &catalog.0),
    Request::Unpublish {
      catalog,
      content,
      reason,
      note,
    } => map
      .text("op", "unpublish")
      .bytes("catalog", &catalog.0)
      .bytes("content", &content.0)
      .text("reason", reason.name())
      .opt("note", note.clone().map(Value::Text)),
  };
  canonical_bytes(map.build()).map_err(|e| invalid(e.0))
}

/// Decodes a request and checks its version and cookie.
fn decode_request(bytes: &[u8], cookie: &blake3::Hash) -> Result<Request, NodeError> {
  let cbor = |e: kimquy_content::cbor::CborError| invalid(e.0);
  let mut fields = Fields::new(decode_canonical(bytes).map_err(cbor)?).map_err(cbor)?;
  let version = fields.uint("v").map_err(cbor)?;
  if version != VERSION {
    return Err(invalid(format!(
      "control protocol {version} is not supported; this node speaks {VERSION}"
    )));
  }
  // `blake3::Hash` compares in constant time.
  if blake3::hash(&fields.bytes("cookie").map_err(cbor)?) != *cookie {
    return Err(invalid("wrong control cookie"));
  }
  let op = fields.text("op").map_err(cbor)?;
  let request = match op.as_str() {
    "create-catalog" => Request::CreateCatalog {
      name: fields.text("name").map_err(cbor)?,
      contact: fields.text("contact").map_err(cbor)?,
      defaults: PublisherParams::decode(fields.take("defaults").map_err(cbor)?)?,
      recovery_out: absolute(fields.text("recovery_out").map_err(cbor)?)?,
    },
    "publish" => {
      let catalog = CatalogId(fields.hash("catalog").map_err(cbor)?);
      let file = absolute(fields.text("file").map_err(cbor)?)?;
      let path = fields.text("path").map_err(cbor)?;
      let title = fields.text("title").map_err(cbor)?;
      let media_type = fields.text_opt("media_type").map_err(cbor)?;
      let sources = fields
        .array("sources")
        .map_err(cbor)?
        .into_iter()
        .map(|pair| match pair {
          Value::Array(pair) => match <[Value; 2]>::try_from(pair) {
            Ok([Value::Text(scheme), Value::Text(id)]) => Ok(SourceRef { scheme, id }),
            _ => Err(invalid("a source is a scheme and an identifier")),
          },
          _ => Err(invalid("a source is a scheme and an identifier")),
        })
        .collect::<Result<Vec<_>, _>>()?;
      let (license, attribution) = License::decode(fields.take("license").map_err(cbor)?)?;
      Request::Publish {
        catalog,
        file,
        info: FileInfo {
          path,
          title,
          media_type,
          license,
          attribution,
          sources,
        },
      }
    }
    "unpublish" => Request::Unpublish {
      catalog: CatalogId(fields.hash("catalog").map_err(cbor)?),
      content: ContentId(fields.hash("content").map_err(cbor)?),
      reason: RemovalReason::from_name(&fields.text("reason").map_err(cbor)?)?,
      note: fields.text_opt("note").map_err(cbor)?,
    },
    "read" => Request::Read {
      content: ContentId(fields.hash("content").map_err(cbor)?),
      out: absolute(fields.text("out").map_err(cbor)?)?,
    },
    "status" => Request::Status {
      catalog: CatalogId(fields.hash("catalog").map_err(cbor)?),
    },
    "import" => Request::Import {
      folder: absolute(fields.text("folder").map_err(cbor)?)?,
    },
    other => return Err(invalid(format!("unknown control request {other}"))),
  };
  fields.finish().map_err(cbor)?;
  Ok(request)
}

fn encode_reply(reply: &Result<Reply, String>) -> Result<Vec<u8>, NodeError> {
  let map = match reply {
    Ok(Reply::Catalog(catalog)) => MapBuilder::new().bytes("catalog", &catalog.0),
    Ok(Reply::Content(content)) => MapBuilder::new().bytes("content", &content.0),
    Ok(Reply::Removed) => MapBuilder::new().bool("removed", true),
    Ok(Reply::Read(read)) => MapBuilder::new().value(
      "read",
      MapBuilder::new()
        .uint("from_store", read.from_store)
        .uint("from_holders", read.from_holders)
        .uint("from_sources", read.from_sources)
        .build(),
    ),
    Ok(Reply::Imported(imported)) => MapBuilder::new().value(
      "imported",
      MapBuilder::new()
        .uint("hashed", imported.hashed)
        .uint("imported", imported.imported)
        .uint("mismatched", imported.mismatched)
        .build(),
    ),
    Ok(Reply::Status(status)) => MapBuilder::new().value("status", encode_status(status)),
    Err(message) => MapBuilder::new().text("error", message),
  };
  canonical_bytes(map.build()).map_err(|e| invalid(e.0))
}

fn decode_reply(bytes: &[u8]) -> Result<Reply, NodeError> {
  let cbor = |e: kimquy_content::cbor::CborError| invalid(e.0);
  let mut fields = Fields::new(decode_canonical(bytes).map_err(cbor)?).map_err(cbor)?;
  if let Some(message) = fields.text_opt("error").map_err(cbor)? {
    return Err(NodeError::Refused(message));
  }
  if let Some(catalog) = fields.hash_opt("catalog").map_err(cbor)? {
    return Ok(Reply::Catalog(CatalogId(catalog)));
  }
  if let Some(content) = fields.hash_opt("content").map_err(cbor)? {
    return Ok(Reply::Content(ContentId(content)));
  }
  if fields.bool_opt("removed").map_err(cbor)? == Some(true) {
    return Ok(Reply::Removed);
  }
  if let Some(read) = fields.take_opt("read") {
    let mut counts = Fields::new(read).map_err(cbor)?;
    return Ok(Reply::Read(ReadReport {
      from_store: counts.uint("from_store").map_err(cbor)?,
      from_holders: counts.uint("from_holders").map_err(cbor)?,
      from_sources: counts.uint("from_sources").map_err(cbor)?,
    }));
  }
  if let Some(status) = fields.take_opt("status") {
    return Ok(Reply::Status(decode_status(status)?));
  }
  if let Some(imported) = fields.take_opt("imported") {
    let mut counts = Fields::new(imported).map_err(cbor)?;
    return Ok(Reply::Imported(Imported {
      hashed: counts.uint("hashed").map_err(cbor)?,
      imported: counts.uint("imported").map_err(cbor)?,
      mismatched: counts.uint("mismatched").map_err(cbor)?,
    }));
  }
  Err(invalid("the node sent a reply this command does not know"))
}

fn text_opt(value: &Option<String>) -> Option<Value> {
  value.clone().map(Value::Text)
}

fn standing_name(standing: HolderStanding) -> &'static str {
  match standing {
    HolderStanding::Proven => "proven",
    HolderStanding::Unproven => "unproven",
    HolderStanding::Lost => "lost",
  }
}

fn encode_status(status: &CatalogStatus) -> Value {
  let holders = status
    .holders
    .iter()
    .map(|h| {
      MapBuilder::new()
        .bytes("public_key", &h.public_key)
        .uint("capacity", h.capacity)
        .opt("declared_country", text_opt(&h.declared.country))
        .opt("declared_network", text_opt(&h.declared.network))
        .opt("country", text_opt(&h.counted.country))
        .opt("network", text_opt(&h.counted.network))
        .text("standing", standing_name(h.standing))
        .bool("answered", h.answered)
        .build()
    })
    .collect();
  let listed = status
    .listed
    .iter()
    .map(|f| {
      MapBuilder::new()
        .bytes("content", &f.content.0)
        .text("path", &f.path)
        .uint("below_target", u64::from(f.below_target))
        .uint("fewest_live", u64::from(f.fewest_live))
        .uint("target", u64::from(f.target))
        .uint("data", u64::from(f.data))
        .build()
    })
    .collect();
  MapBuilder::new()
    .value("holders", Value::Array(holders))
    .uint("files", status.files)
    .uint("unknown", status.unknown)
    .uint("below_target", status.below_target)
    .value("listed", Value::Array(listed))
    .build()
}

fn decode_status(value: Value) -> Result<CatalogStatus, NodeError> {
  let cbor = |e: kimquy_content::cbor::CborError| invalid(e.0);
  let small = |n: u64| u32::try_from(n).map_err(|_| invalid("a count in the status is too large"));
  let mut fields = Fields::new(value).map_err(cbor)?;
  let mut holders = Vec::new();
  for holder in fields.array("holders").map_err(cbor)? {
    let mut h = Fields::new(holder).map_err(cbor)?;
    holders.push(HolderStatus {
      public_key: h.hash("public_key").map_err(cbor)?,
      capacity: h.uint("capacity").map_err(cbor)?,
      declared: Location {
        country: h.text_opt("declared_country").map_err(cbor)?,
        network: h.text_opt("declared_network").map_err(cbor)?,
      },
      counted: Location {
        country: h.text_opt("country").map_err(cbor)?,
        network: h.text_opt("network").map_err(cbor)?,
      },
      standing: match h.text("standing").map_err(cbor)?.as_str() {
        "proven" => HolderStanding::Proven,
        "unproven" => HolderStanding::Unproven,
        "lost" => HolderStanding::Lost,
        other => return Err(invalid(format!("unknown standing {other}"))),
      },
      answered: h.bool_opt("answered").map_err(cbor)? == Some(true),
    });
  }
  let mut listed = Vec::new();
  for file in fields.array("listed").map_err(cbor)? {
    let mut f = Fields::new(file).map_err(cbor)?;
    listed.push(FileStatus {
      content: ContentId(f.hash("content").map_err(cbor)?),
      path: f.text("path").map_err(cbor)?,
      below_target: small(f.uint("below_target").map_err(cbor)?)?,
      fewest_live: small(f.uint("fewest_live").map_err(cbor)?)?,
      target: small(f.uint("target").map_err(cbor)?)?,
      data: small(f.uint("data").map_err(cbor)?)?,
    });
  }
  Ok(CatalogStatus {
    holders,
    files: fields.uint("files").map_err(cbor)?,
    unknown: fields.uint("unknown").map_err(cbor)?,
    below_target: fields.uint("below_target").map_err(cbor)?,
    listed,
  })
}

fn frame_length(bytes: [u8; 4]) -> io::Result<usize> {
  let length = u32::from_be_bytes(bytes);
  if length > MAX_FRAME {
    return Err(io::Error::new(
      io::ErrorKind::InvalidData,
      "control frame too large",
    ));
  }
  Ok(length as usize)
}

fn frame(bytes: &[u8]) -> io::Result<Vec<u8>> {
  let length = u32::try_from(bytes.len())
    .ok()
    .filter(|&n| n <= MAX_FRAME)
    .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "control frame too large"))?;
  let mut framed = length.to_be_bytes().to_vec();
  framed.extend_from_slice(bytes);
  Ok(framed)
}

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
  pub(crate) async fn serve(self, node: Arc<Node>, changed: Arc<Notify>, stop: Arc<Notify>) {
    let mut connections = JoinSet::new();
    loop {
      tokio::select! {
        accepted = self.listener.accept() => {
          if let Ok((stream, _)) = accepted {
            connections.spawn(answer(stream, self.cookie, Arc::clone(&node), Arc::clone(&changed)));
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
  let reply = match decode_request(&bytes, &cookie) {
    Ok(Request::Read { content, out }) => node
      .read(content, &out)
      .await
      .map(Reply::Read)
      .map_err(|e| e.to_string()),
    Ok(Request::Status { catalog }) => node
      .status(catalog)
      .await
      .map(Reply::Status)
      .map_err(|e| e.to_string()),
    Ok(request) => match tokio::task::spawn_blocking({
      let commands = node.commands();
      move || commands.apply(request)
    })
    .await
    {
      Ok(Ok(reply)) => {
        changed.notify_one();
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
