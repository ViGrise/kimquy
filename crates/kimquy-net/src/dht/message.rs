//! DHT requests and answers, one pair per QUIC stream on `kimquy/dht/1`.
//!
//! Both carry the sender's signed address record, so each side learns the
//! other's contact from the exchange.

use ciborium::Value;
use kimquy_content::cbor::{Fields, MapBuilder, as_bytes, canonical_bytes, decode_canonical};

use super::records::{AddressRecord, NodeId, check};
use super::store::ValueKind;
use crate::NetError;

/// ALPN of the DHT protocol, version 1.
pub const DHT_ALPN: &[u8] = b"kimquy/dht/1";

pub(crate) const MAX_REQUEST: usize = 2 * 1024 * 1024;
pub(crate) const MAX_RESPONSE: usize = 4 * 1024 * 1024;
/// Largest catalog head a node stores for others.
pub(crate) const MAX_HEAD: usize = 1024 * 1024;

/// What a DHT request asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Query {
  /// Whether the peer is alive.
  Ping,
  /// The peer's contacts closest to a NodeID.
  FindNode(NodeId),
  /// The peer's values for a key, and its contacts closest to it.
  FindValue(ValueKind, [u8; 32]),
  /// Keep a value under a key.
  Store(ValueKind, [u8; 32], Vec<u8>),
}

/// A DHT request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DhtRequest {
  /// The sender's contact, when it can be reached.
  pub from: Option<AddressRecord>,
  /// What it asks.
  pub query: Query,
}

/// A DHT answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DhtResponse {
  /// The answering node's contact.
  pub from: Option<AddressRecord>,
  /// Contacts close to the key asked about.
  pub nodes: Vec<AddressRecord>,
  /// Values found under the key.
  pub values: Vec<Vec<u8>>,
  /// Whether a store was kept.
  pub stored: bool,
}

impl DhtRequest {
  /// Encodes the request.
  pub fn encode(&self) -> Result<Vec<u8>, NetError> {
    let key_map = |kind: ValueKind, key: &[u8; 32]| {
      MapBuilder::new()
        .text("kind", kind.name())
        .bytes("key", key)
    };
    let map = match &self.query {
      Query::Ping => MapBuilder::new().bool("ping", true),
      Query::FindNode(target) => MapBuilder::new().bytes("find_node", &target.0),
      Query::FindValue(kind, key) => {
        MapBuilder::new().value("find_value", key_map(*kind, key).build())
      }
      Query::Store(kind, key, value) => {
        MapBuilder::new().value("store", key_map(*kind, key).bytes("value", value).build())
      }
    };
    let from = self
      .from
      .as_ref()
      .map(|r| r.encode().map(Value::Bytes))
      .transpose()?;
    Ok(canonical_bytes(map.opt("from", from).build())?)
  }

  /// Decodes a request; the sender's record is verified.
  pub fn decode(bytes: &[u8]) -> Result<Self, NetError> {
    check(bytes.len() <= MAX_REQUEST, "DHT request too large")?;
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    let from = fields
      .take_opt("from")
      .map(|v| AddressRecord::decode(&as_bytes(v, "from")?))
      .transpose()?;
    let key_of = |value: Value| -> Result<(ValueKind, [u8; 32], Fields), NetError> {
      let mut f = Fields::new(value)?;
      let kind = f.text("kind")?;
      let kind = ValueKind::from_name(&kind)
        .ok_or_else(|| NetError::Protocol(format!("unknown value kind {kind}")))?;
      let key = f.hash("key")?;
      Ok((kind, key, f))
    };
    let query = if fields.bool_opt("ping")? == Some(true) {
      Query::Ping
    } else if let Some(target) = fields.hash_opt("find_node")? {
      Query::FindNode(NodeId(target))
    } else if let Some(value) = fields.take_opt("find_value") {
      let (kind, key, rest) = key_of(value)?;
      closed(rest)?;
      Query::FindValue(kind, key)
    } else {
      let (kind, key, mut rest) = key_of(fields.take("store")?)?;
      let value = rest.bytes("value")?;
      closed(rest)?;
      Query::Store(kind, key, value)
    };
    closed(fields)?;
    Ok(Self { from, query })
  }
}

impl DhtResponse {
  /// Encodes the answer.
  pub fn encode(&self) -> Result<Vec<u8>, NetError> {
    let list = |items: Vec<Value>| (!items.is_empty()).then_some(Value::Array(items));
    let nodes = self
      .nodes
      .iter()
      .map(|r| r.encode().map(Value::Bytes))
      .collect::<Result<Vec<_>, _>>()?;
    let from = self
      .from
      .as_ref()
      .map(|r| r.encode().map(Value::Bytes))
      .transpose()?;
    let map = MapBuilder::new()
      .opt("from", from)
      .opt("nodes", list(nodes))
      .opt(
        "values",
        list(
          self
            .values
            .iter()
            .map(|v| Value::Bytes(v.clone()))
            .collect(),
        ),
      )
      .opt("stored", self.stored.then_some(Value::Bool(true)));
    Ok(canonical_bytes(map.build())?)
  }

  /// Decodes an answer. Contacts that fail verification are dropped, so one
  /// bad entry does not spoil the rest.
  pub fn decode(bytes: &[u8]) -> Result<Self, NetError> {
    check(bytes.len() <= MAX_RESPONSE, "DHT answer too large")?;
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    let from = fields
      .take_opt("from")
      .map(|v| AddressRecord::decode(&as_bytes(v, "from")?))
      .transpose()?;
    let nodes = fields
      .array_opt("nodes")?
      .unwrap_or_default()
      .into_iter()
      .filter_map(|v| {
        as_bytes(v, "node")
          .ok()
          .and_then(|b| AddressRecord::decode(&b).ok())
      })
      .collect();
    let values = fields
      .array_opt("values")?
      .unwrap_or_default()
      .into_iter()
      .map(|v| as_bytes(v, "value"))
      .collect::<Result<_, _>>()?;
    let stored = fields.bool_opt("stored")?.unwrap_or(false);
    closed(fields)?;
    Ok(Self {
      from,
      nodes,
      values,
      stored,
    })
  }
}

fn closed(fields: Fields) -> Result<(), NetError> {
  check(
    fields.finish()?.is_empty(),
    "DHT messages take no extension keys",
  )
}
