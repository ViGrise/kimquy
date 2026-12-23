//! NodeIDs and the signed records the DHT stores.

use std::fmt;
use std::net::SocketAddr;

use ciborium::Value;
use iroh::{EndpointAddr, PublicKey, SecretKey, Signature};
use kimquy_content::cbor::{Fields, MapBuilder, as_text, canonical_bytes, decode_canonical};
use kimquy_content::write_hex;

use crate::NetError;

/// Leading zero bits a node's proof of work must have. A protocol constant:
/// changing it needs a new DHT protocol version.
pub const POW_BITS: u32 = 20;

const POW_CONTEXT: &str = "kimquy-dht-node-pow-v1";
const ADDRESS_DOMAIN: &str = "kimquy-dht-address-v1";
const HOLDER_DOMAIN: &str = "kimquy-dht-holder-v1";
pub(super) const MAX_ADDRS: usize = 8;
const MAX_RELAY: usize = 256;
const MAX_NETWORK: usize = 64;
/// Largest encoded address or holder record, in bytes.
pub(crate) const MAX_RECORD: usize = 2048;

/// A node's place in the DHT: the BLAKE3 hash of its public key.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub [u8; 32]);

impl NodeId {
  /// The NodeID of `public_key`.
  pub fn of(public_key: &[u8; 32]) -> Self {
    Self(*blake3::hash(public_key).as_bytes())
  }

  /// XOR distance to `other`, compared as a big-endian number.
  pub fn distance(&self, other: &NodeId) -> [u8; 32] {
    let mut d = [0; 32];
    for (i, byte) in d.iter_mut().enumerate() {
      *byte = self.0[i] ^ other.0[i];
    }
    d
  }

  /// Index of the bucket `other` falls in: the number of leading bits the
  /// two IDs share. `None` for the same ID.
  pub fn bucket_of(&self, other: &NodeId) -> Option<usize> {
    let shared = leading_zero_bits(&self.distance(other));
    (shared < 256).then_some(shared as usize)
  }
}

impl fmt::Debug for NodeId {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "NodeId(")?;
    write_hex(f, &self.0[..8])?;
    write!(f, "…)")
  }
}

/// Whether `nonce` is a valid proof of work for `public_key`.
pub fn pow_valid(public_key: &[u8; 32], nonce: u64) -> bool {
  let mut hasher = blake3::Hasher::new_derive_key(POW_CONTEXT);
  hasher.update(public_key);
  hasher.update(&nonce.to_le_bytes());
  leading_zero_bits(hasher.finalize().as_bytes()) >= POW_BITS
}

pub(crate) fn leading_zero_bits(bytes: &[u8]) -> u32 {
  let mut zeros = 0;
  for byte in bytes {
    zeros += byte.leading_zeros();
    if *byte != 0 {
      break;
    }
  }
  zeros
}

/// Finds the lowest valid proof-of-work nonce for `public_key`. Costs about
/// 2^[`POW_BITS`] hashes; nodes compute it once and keep it with their key.
pub fn find_pow(public_key: &[u8; 32]) -> u64 {
  (0..)
    .find(|nonce| pow_valid(public_key, *nonce))
    .unwrap_or(0)
}

/// Where a node can be reached, signed by the node: its home relay and, for
/// a public node, its direct addresses. Stored in the DHT under its NodeID
/// and sent with every DHT request and answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddressRecord {
  /// The node's public key.
  pub public_key: [u8; 32],
  /// Proof-of-work nonce for the public key.
  pub nonce: u64,
  /// Home relay URL.
  pub relay: Option<String>,
  /// Direct addresses; empty for a relay-only node.
  pub addrs: Vec<SocketAddr>,
  /// When the record was signed, in seconds since the Unix epoch.
  pub time: u64,
  signature: [u8; 64],
}

impl AddressRecord {
  /// Signs a record for the node holding `secret`.
  pub fn sign(
    secret: &SecretKey,
    nonce: u64,
    relay: Option<String>,
    addrs: Vec<SocketAddr>,
    time: u64,
  ) -> Result<Self, NetError> {
    let mut record = Self {
      public_key: *secret.public().as_bytes(),
      nonce,
      relay,
      addrs,
      time,
      signature: [0; 64],
    };
    record.signature = secret
      .sign(&signed(ADDRESS_DOMAIN, record.unsigned())?)
      .to_bytes();
    Ok(record)
  }

  /// The node's NodeID.
  pub fn node_id(&self) -> NodeId {
    NodeId::of(&self.public_key)
  }

  /// How Iroh connects to the node.
  pub fn endpoint_addr(&self) -> Result<EndpointAddr, NetError> {
    let key =
      PublicKey::from_bytes(&self.public_key).map_err(|e| NetError::Protocol(e.to_string()))?;
    let mut addr = EndpointAddr::new(key);
    if let Some(relay) = &self.relay {
      addr = addr.with_relay_url(
        relay
          .parse()
          .map_err(|_| NetError::Protocol(format!("bad relay URL {relay}")))?,
      );
    }
    for ip in &self.addrs {
      addr = addr.with_ip_addr(*ip);
    }
    Ok(addr)
  }

  /// Checks limits, the proof of work and the signature.
  pub fn verify(&self) -> Result<(), NetError> {
    check(self.addrs.len() <= MAX_ADDRS, "too many addresses")?;
    check(
      self.relay.as_ref().is_none_or(|r| r.len() <= MAX_RELAY),
      "relay URL too long",
    )?;
    check(
      self.relay.is_some() || !self.addrs.is_empty(),
      "an address record names no address",
    )?;
    check(
      pow_valid(&self.public_key, self.nonce),
      "the node's proof of work is invalid",
    )?;
    verify(
      &self.public_key,
      ADDRESS_DOMAIN,
      self.unsigned(),
      &self.signature,
    )
  }

  /// Encodes the signed record.
  pub fn encode(&self) -> Result<Vec<u8>, NetError> {
    Ok(canonical_bytes(
      self.unsigned().bytes("signature", &self.signature).build(),
    )?)
  }

  /// Decodes and verifies a record.
  pub fn decode(bytes: &[u8]) -> Result<Self, NetError> {
    check(bytes.len() <= MAX_RECORD, "address record too large")?;
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    let record = Self {
      public_key: fields.hash("public_key")?,
      nonce: fields.uint("nonce")?,
      relay: fields.text_opt("relay")?,
      addrs: fields
        .array_opt("addrs")?
        .unwrap_or_default()
        .into_iter()
        .map(|v| {
          let text = as_text(v, "address")?;
          text
            .parse()
            .map_err(|_| NetError::Protocol(format!("bad address {text}")))
        })
        .collect::<Result<_, NetError>>()?,
      time: fields.uint("time")?,
      signature: signature(fields.bytes("signature")?)?,
    };
    closed(fields)?;
    record.verify()?;
    Ok(record)
  }

  fn unsigned(&self) -> MapBuilder {
    let addrs = (!self.addrs.is_empty()).then(|| {
      Value::Array(
        self
          .addrs
          .iter()
          .map(|a| Value::Text(a.to_string()))
          .collect(),
      )
    });
    MapBuilder::new()
      .bytes("public_key", &self.public_key)
      .uint("nonce", self.nonce)
      .opt("relay", self.relay.as_ref().map(|r| Value::Text(r.clone())))
      .opt("addrs", addrs)
      .uint("time", self.time)
  }
}

/// A node's promise to hold content of a catalog, signed by the node and
/// stored in the DHT under the CatalogID. It carries no IP address, so
/// relay-fronted nodes can be holders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HolderRecord {
  /// The catalog.
  pub catalog: [u8; 32],
  /// The holder's public key.
  pub public_key: [u8; 32],
  /// Proof-of-work nonce for the public key.
  pub nonce: u64,
  /// Bytes the node gives the catalog.
  pub capacity: u64,
  /// Declared country, ISO 3166-1 alpha-2.
  pub country: Option<String>,
  /// Declared network, such as an autonomous system number (`AS64500`).
  pub network: Option<String>,
  /// When the record was signed, in seconds since the Unix epoch.
  pub time: u64,
  signature: [u8; 64],
}

impl HolderRecord {
  /// Signs a holder record for the node holding `secret`.
  #[allow(clippy::too_many_arguments)]
  pub fn sign(
    secret: &SecretKey,
    nonce: u64,
    catalog: [u8; 32],
    capacity: u64,
    country: Option<String>,
    network: Option<String>,
    time: u64,
  ) -> Result<Self, NetError> {
    let mut record = Self {
      catalog,
      public_key: *secret.public().as_bytes(),
      nonce,
      capacity,
      country,
      network,
      time,
      signature: [0; 64],
    };
    record.verify_limits()?;
    record.signature = secret
      .sign(&signed(HOLDER_DOMAIN, record.unsigned())?)
      .to_bytes();
    Ok(record)
  }

  /// Checks limits, the proof of work and the signature.
  pub fn verify(&self) -> Result<(), NetError> {
    self.verify_limits()?;
    check(
      pow_valid(&self.public_key, self.nonce),
      "the holder's proof of work is invalid",
    )?;
    verify(
      &self.public_key,
      HOLDER_DOMAIN,
      self.unsigned(),
      &self.signature,
    )
  }

  fn verify_limits(&self) -> Result<(), NetError> {
    check(
      self
        .country
        .as_ref()
        .is_none_or(|c| c.len() == 2 && c.bytes().all(|b| b.is_ascii_uppercase())),
      "country must be an ISO 3166 code",
    )?;
    check(
      self.network.as_ref().is_none_or(|n| n.len() <= MAX_NETWORK),
      "network name too long",
    )
  }

  /// Encodes the signed record.
  pub fn encode(&self) -> Result<Vec<u8>, NetError> {
    Ok(canonical_bytes(
      self.unsigned().bytes("signature", &self.signature).build(),
    )?)
  }

  /// Decodes and verifies a record.
  pub fn decode(bytes: &[u8]) -> Result<Self, NetError> {
    check(bytes.len() <= MAX_RECORD, "holder record too large")?;
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    let record = Self {
      catalog: fields.hash("catalog")?,
      public_key: fields.hash("public_key")?,
      nonce: fields.uint("nonce")?,
      capacity: fields.uint("capacity")?,
      country: fields.text_opt("country")?,
      network: fields.text_opt("network")?,
      time: fields.uint("time")?,
      signature: signature(fields.bytes("signature")?)?,
    };
    closed(fields)?;
    record.verify()?;
    Ok(record)
  }

  fn unsigned(&self) -> MapBuilder {
    let text = |s: &Option<String>| s.as_ref().map(|s| Value::Text(s.clone()));
    MapBuilder::new()
      .bytes("catalog", &self.catalog)
      .bytes("public_key", &self.public_key)
      .uint("nonce", self.nonce)
      .uint("capacity", self.capacity)
      .opt("country", text(&self.country))
      .opt("network", text(&self.network))
      .uint("time", self.time)
  }
}

pub(crate) fn signed(domain: &str, unsigned: MapBuilder) -> Result<Vec<u8>, NetError> {
  let mut message = domain.as_bytes().to_vec();
  message.extend(canonical_bytes(unsigned.build())?);
  Ok(message)
}

pub(crate) fn verify(
  public_key: &[u8; 32],
  domain: &str,
  unsigned: MapBuilder,
  signature: &[u8; 64],
) -> Result<(), NetError> {
  let bad = || NetError::Protocol(format!("bad signature on {domain}"));
  let key = PublicKey::from_bytes(public_key).map_err(|_| bad())?;
  key
    .verify(
      &signed(domain, unsigned)?,
      &Signature::from_bytes(signature),
    )
    .map_err(|_| bad())
}

pub(crate) fn signature(bytes: Vec<u8>) -> Result<[u8; 64], NetError> {
  bytes
    .try_into()
    .map_err(|_| NetError::Protocol("signature has the wrong length".into()))
}

pub(crate) fn closed(fields: Fields) -> Result<(), NetError> {
  check(
    fields.finish()?.is_empty(),
    "DHT records take no extension keys",
  )
}

pub(crate) fn check(cond: bool, message: &str) -> Result<(), NetError> {
  if cond {
    Ok(())
  } else {
    Err(NetError::Protocol(message.into()))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn records_with_a_changed_field_or_no_work_are_refused() -> Result<(), NetError> {
    let secret = SecretKey::from_bytes(&[7; 32]);
    let nonce = find_pow(secret.public().as_bytes());
    let addr: SocketAddr = "192.0.2.1:4433"
      .parse()
      .map_err(|_| NetError::Protocol("addr".into()))?;
    let record = AddressRecord::sign(&secret, nonce, None, vec![addr], 1_800_000_000)?;
    assert_eq!(AddressRecord::decode(&record.encode()?)?, record);

    let mut moved = record.clone();
    moved.addrs = vec![
      "198.51.100.1:4433"
        .parse()
        .map_err(|_| NetError::Protocol("addr".into()))?,
    ];
    assert!(AddressRecord::decode(&moved.encode()?).is_err());

    let lazy = (0..)
      .find(|n| !pow_valid(secret.public().as_bytes(), *n))
      .unwrap_or(0);
    let unworked = AddressRecord::sign(&secret, lazy, None, vec![addr], 1_800_000_000)?;
    assert!(unworked.verify().is_err());

    let holder = HolderRecord::sign(
      &secret,
      nonce,
      [1; 32],
      10,
      Some("VN".into()),
      None,
      1_800_000_000,
    )?;
    let mut other_catalog = holder.clone();
    other_catalog.catalog = [2; 32];
    assert!(other_catalog.verify().is_err());
    assert!(HolderRecord::sign(&secret, nonce, [1; 32], 10, Some("vn".into()), None, 0).is_err());
    Ok(())
  }
}
