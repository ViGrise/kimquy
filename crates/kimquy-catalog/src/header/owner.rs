//! Ownership items of a catalog: the genesis, recovery resets, and the request
//! of a node that takes a catalog over.

use kimquy_content::cbor::{Fields, MapBuilder, canonical_bytes, decode_canonical};

use super::{Header, MAX_HEADER, check_format, closed};
use crate::ensure;
use crate::keys::sign;
use crate::{CATALOG_FORMAT, CatalogError, CatalogId, KeyId, PublicKey, SigningKey};

const REQUEST_DOMAIN: &str = "kimquy-catalog-owner-request-v3";
const REQUEST_FORMAT: u64 = 3;
const RESET_DOMAIN: &str = "kimquy-catalog-reset-v2";
const MAX_RESET: usize = 8192;
const MAX_OWNER_REQUEST: usize = MAX_HEADER + 8192;

/// The first owner key and the first recovery key of a catalog, named by their
/// hashes. Its own hash is the [`CatalogId`], so a stolen owner key cannot name
/// a different recovery key for the catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Genesis {
  /// The first owner key.
  pub owner: KeyId,
  /// The first recovery key.
  pub recovery: KeyId,
}

impl Genesis {
  /// Encodes the genesis.
  pub fn encode(&self) -> Result<Vec<u8>, CatalogError> {
    let map = MapBuilder::new()
      .uint("format", CATALOG_FORMAT)
      .bytes("owner", &self.owner.0)
      .bytes("recovery", &self.recovery.0);
    Ok(canonical_bytes(map.build())?)
  }

  /// Decodes a genesis.
  pub fn decode(bytes: &[u8]) -> Result<Self, CatalogError> {
    ensure(bytes.len() <= MAX_RESET, || "genesis is too large".into())?;
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    check_format(&mut fields)?;
    let genesis = Self {
      owner: KeyId(fields.hash("owner")?),
      recovery: KeyId(fields.hash("recovery")?),
    };
    closed(fields, "genesis")?;
    Ok(genesis)
  }

  /// The catalog's identifier.
  pub fn id(&self) -> Result<CatalogId, CatalogError> {
    Ok(CatalogId(*blake3::hash(&self.encode()?).as_bytes()))
  }
}

/// What a node that takes a catalog over gives its owner: the first header it
/// signs as the new owner, and the recovery key that counts from then on. The
/// owner spends the current recovery key on a [`Reset`] that names both.
#[derive(Debug, Clone, PartialEq)]
pub struct OwnerRequest {
  /// Number of the reset that hands the catalog over.
  pub epoch: u64,
  /// The next recovery key, which the new owner holds.
  pub next_recovery: KeyId,
  /// The first header of the new owner, signed with its key.
  pub header: Header,
  signature: Vec<u8>,
}

impl OwnerRequest {
  /// Asks to own the catalog of `header`, which `next` signed.
  pub fn sign(
    next: &SigningKey,
    epoch: u64,
    next_recovery: KeyId,
    header: Header,
  ) -> Result<Self, CatalogError> {
    let mut request = Self {
      epoch,
      next_recovery,
      header,
      signature: Vec::new(),
    };
    request.signature = sign(next, REQUEST_DOMAIN, request.unsigned()?.build())?;
    Ok(request)
  }

  /// Encodes the request.
  pub fn encode(&self) -> Result<Vec<u8>, CatalogError> {
    let map = self.unsigned()?.bytes("signature", &self.signature);
    Ok(canonical_bytes(map.build())?)
  }

  /// Decodes a request and checks that one key signed it and its header.
  pub fn decode(bytes: &[u8]) -> Result<Self, CatalogError> {
    ensure(bytes.len() <= MAX_OWNER_REQUEST, || {
      "owner request is too large".into()
    })?;
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    let format = fields.uint("format")?;
    ensure(format == REQUEST_FORMAT, || {
      format!("unsupported owner request format {format}")
    })?;
    let request = Self {
      epoch: fields.uint("epoch")?,
      next_recovery: KeyId(fields.hash("next_recovery")?),
      header: Header::decode(&fields.bytes("header")?)?,
      signature: fields.bytes("signature")?,
    };
    closed(fields, "owner request")?;
    request.header.verify_signature()?;
    request.header.owner.verify(
      REQUEST_DOMAIN,
      request.unsigned()?.build(),
      &request.signature,
    )?;
    Ok(request)
  }

  fn unsigned(&self) -> Result<MapBuilder, CatalogError> {
    Ok(
      MapBuilder::new()
        .uint("format", REQUEST_FORMAT)
        .uint("epoch", self.epoch)
        .bytes("next_recovery", &self.next_recovery.0)
        .bytes("header", &self.header.encode()?),
    )
  }
}

/// A recovery reset, the one way a catalog gets another owner key: the
/// recovery key of the current epoch names the new owner key and the next
/// recovery key. No header that an earlier owner key signed counts any more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reset {
  /// The catalog.
  pub catalog: CatalogId,
  /// Number of this reset: 1 for the first, then one more for each.
  pub epoch: u64,
  /// Last header version made before the old owner key was lost.
  pub seq: u64,
  /// The new owner key, from header version `seq + 1` on.
  pub owner: KeyId,
  /// The next recovery key.
  pub next_recovery: KeyId,
  /// The recovery key that signs this reset.
  pub recovery: PublicKey,
  /// When the reset was signed, in seconds since the Unix epoch.
  pub time: u64,
  signature: Vec<u8>,
}

impl Reset {
  /// Signs a reset with the recovery key of epoch `epoch - 1`.
  pub fn sign(
    recovery: &SigningKey,
    catalog: CatalogId,
    epoch: u64,
    seq: u64,
    owner: KeyId,
    next_recovery: KeyId,
    time: u64,
  ) -> Result<Self, CatalogError> {
    let mut reset = Self {
      catalog,
      epoch,
      seq,
      owner,
      next_recovery,
      recovery: PublicKey::of(recovery),
      time,
      signature: Vec::new(),
    };
    reset.signature = sign(recovery, RESET_DOMAIN, reset.unsigned().build())?;
    Ok(reset)
  }

  pub(crate) fn verify_signature(&self) -> Result<(), CatalogError> {
    self
      .recovery
      .verify(RESET_DOMAIN, self.unsigned().build(), &self.signature)
  }

  /// Encodes the signed reset.
  pub fn encode(&self) -> Result<Vec<u8>, CatalogError> {
    Ok(canonical_bytes(
      self.unsigned().bytes("signature", &self.signature).build(),
    )?)
  }

  /// Decodes a signed reset.
  pub fn decode(bytes: &[u8]) -> Result<Self, CatalogError> {
    ensure(bytes.len() <= MAX_RESET, || "reset is too large".into())?;
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    check_format(&mut fields)?;
    let reset = Self {
      catalog: CatalogId(fields.hash("catalog")?),
      epoch: fields.uint("epoch")?,
      seq: fields.uint("seq")?,
      owner: KeyId(fields.hash("owner")?),
      next_recovery: KeyId(fields.hash("next_recovery")?),
      recovery: PublicKey::take(&mut fields, "recovery")?,
      time: fields.uint("time")?,
      signature: fields.bytes("signature")?,
    };
    closed(fields, "reset")?;
    Ok(reset)
  }

  fn unsigned(&self) -> MapBuilder {
    MapBuilder::new()
      .uint("format", CATALOG_FORMAT)
      .bytes("catalog", &self.catalog.0)
      .uint("epoch", self.epoch)
      .uint("seq", self.seq)
      .bytes("owner", &self.owner.0)
      .bytes("next_recovery", &self.next_recovery.0)
      .bytes("recovery", self.recovery.as_bytes())
      .uint("time", self.time)
  }
}
