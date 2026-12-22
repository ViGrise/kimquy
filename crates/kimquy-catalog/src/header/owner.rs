//! Ownership items of a catalog: the genesis, owner handoffs and recovery resets.

use ciborium::Value;
use kimquy_content::cbor::{Fields, MapBuilder, canonical_bytes, decode_canonical};

use super::{check_format, closed};
use crate::ensure;
use crate::keys::sign;
use crate::{CATALOG_FORMAT, CatalogError, CatalogId, KeyId, PublicKey, SigningKey};

const SUCCESSOR_DOMAIN: &str = "kimquy-catalog-successor-v2";
const RESET_DOMAIN: &str = "kimquy-catalog-reset-v2";
const MAX_RESET: usize = 8192;
const MAX_OWNER_REQUEST: usize = 8192;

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

/// The next owner key, named in the last header signed by an owner key that
/// is being retired. The next key signs the CatalogID and the header version
/// to show its holder accepts the handoff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Successor {
  /// The next owner key.
  pub key: PublicKey,
  pub(super) signature: Vec<u8>,
}

impl Successor {
  /// Accepts ownership of `catalog` from header version `seq` on.
  pub fn sign(next: &SigningKey, catalog: CatalogId, seq: u64) -> Result<Self, CatalogError> {
    Ok(Self {
      key: PublicKey::of(next),
      signature: sign(next, SUCCESSOR_DOMAIN, successor_claim(catalog, seq))?,
    })
  }

  pub(crate) fn verify(&self, catalog: CatalogId, seq: u64) -> Result<(), CatalogError> {
    self.key.verify(
      SUCCESSOR_DOMAIN,
      successor_claim(catalog, seq),
      &self.signature,
    )
  }
}

/// A key that asks to own a catalog: its holder accepts the catalog from
/// header version `seq` on, and gives this to the owner, who names the key as
/// successor in that version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerRequest {
  /// The catalog.
  pub catalog: CatalogId,
  /// The header version that hands the catalog over.
  pub seq: u64,
  /// The key, which signed that it accepts.
  pub successor: Successor,
}

impl OwnerRequest {
  /// Accepts ownership of `catalog` from header version `seq` on.
  pub fn sign(next: &SigningKey, catalog: CatalogId, seq: u64) -> Result<Self, CatalogError> {
    Ok(Self {
      catalog,
      seq,
      successor: Successor::sign(next, catalog, seq)?,
    })
  }

  /// Encodes the request.
  pub fn encode(&self) -> Result<Vec<u8>, CatalogError> {
    let map = MapBuilder::new()
      .uint("format", CATALOG_FORMAT)
      .bytes("catalog", &self.catalog.0)
      .uint("seq", self.seq)
      .bytes("key", self.successor.key.as_bytes())
      .bytes("signature", &self.successor.signature);
    Ok(canonical_bytes(map.build())?)
  }

  /// Decodes a request and checks its signature.
  pub fn decode(bytes: &[u8]) -> Result<Self, CatalogError> {
    ensure(bytes.len() <= MAX_OWNER_REQUEST, || {
      "owner request is too large".into()
    })?;
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    check_format(&mut fields)?;
    let request = Self {
      catalog: CatalogId(fields.hash("catalog")?),
      seq: fields.uint("seq")?,
      successor: Successor {
        key: PublicKey::take(&mut fields, "key")?,
        signature: fields.bytes("signature")?,
      },
    };
    closed(fields, "owner request")?;
    request.successor.verify(request.catalog, request.seq)?;
    Ok(request)
  }
}

fn successor_claim(catalog: CatalogId, seq: u64) -> Value {
  MapBuilder::new()
    .bytes("catalog", &catalog.0)
    .uint("seq", seq)
    .build()
}

/// A recovery reset: the recovery key of the current epoch names a new owner
/// key and the next recovery key. Headers after `seq` signed by earlier
/// owner keys are dropped.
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
