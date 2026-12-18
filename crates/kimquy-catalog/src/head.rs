//! A catalog head: what a node knows of who controls a catalog and which
//! branch versions are current, as stored in the DHT and served to peers.

use ciborium::Value;
use kimquy_content::cbor::{Fields, MapBuilder, as_bytes, canonical_bytes, decode_canonical};

use crate::header::{check_format, closed};
use crate::{
  BranchRoot, CATALOG_FORMAT, CatalogError, CatalogId, Genesis, Header, HeaderChain, Reset,
  VerifiedCatalog, ensure,
};

/// Largest encoded head, in bytes.
pub const MAX_HEAD: usize = 1024 * 1024;

/// The genesis, the resets and handoff headers that apply, the current
/// header, and the current branch root of each signer.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogHead {
  /// The catalog's genesis.
  pub genesis: Genesis,
  /// Resets and handoffs that apply, then the current header.
  pub headers: Vec<Header>,
  /// Resets that apply.
  pub resets: Vec<Reset>,
  /// Current branch roots, one per signer.
  pub roots: Vec<BranchRoot>,
}

impl CatalogHead {
  /// The head of a verified catalog with the current roots among `roots`.
  pub fn new<'a>(
    verified: &VerifiedCatalog,
    genesis: Genesis,
    roots: impl IntoIterator<Item = &'a BranchRoot>,
  ) -> Self {
    let mut headers = verified.handoffs.clone();
    if !headers.contains(&verified.header) {
      headers.push(verified.header.clone());
    }
    Self {
      genesis,
      headers,
      resets: verified.resets.clone(),
      roots: verified.current_branches(roots),
    }
  }

  /// Checks the owner chain and returns the verified catalog with the
  /// current branch roots.
  pub fn verify(&self) -> Result<(VerifiedCatalog, Vec<BranchRoot>), CatalogError> {
    let chain = HeaderChain {
      genesis: self.genesis.clone(),
      headers: self.headers.clone(),
      resets: self.resets.clone(),
    };
    let verified = chain.verify()?;
    let roots = verified.current_branches(&self.roots);
    Ok((verified, roots))
  }

  /// The catalog this head belongs to.
  pub fn catalog(&self) -> Result<CatalogId, CatalogError> {
    self.genesis.id()
  }

  /// Combines two heads of the same catalog into the smallest head that
  /// holds everything that counts in either, so heads from many peers merge
  /// in any order to the same result.
  pub fn merge(&self, other: &CatalogHead) -> Result<CatalogHead, CatalogError> {
    ensure(self.genesis == other.genesis, || {
      "the heads belong to different catalogs".into()
    })?;
    let chain = HeaderChain {
      genesis: self.genesis.clone(),
      headers: self.headers.iter().chain(&other.headers).cloned().collect(),
      resets: self.resets.iter().chain(&other.resets).cloned().collect(),
    };
    let verified = chain.verify()?;
    Ok(Self::new(
      &verified,
      self.genesis.clone(),
      self.roots.iter().chain(&other.roots),
    ))
  }

  /// Encodes the head.
  pub fn encode(&self) -> Result<Vec<u8>, CatalogError> {
    let list = |items: Vec<Vec<u8>>| Value::Array(items.into_iter().map(Value::Bytes).collect());
    let map = MapBuilder::new()
      .uint("format", CATALOG_FORMAT)
      .bytes("genesis", &self.genesis.encode()?)
      .value(
        "headers",
        list(
          self
            .headers
            .iter()
            .map(Header::encode)
            .collect::<Result<_, _>>()?,
        ),
      )
      .value(
        "resets",
        list(
          self
            .resets
            .iter()
            .map(Reset::encode)
            .collect::<Result<_, _>>()?,
        ),
      )
      .value(
        "roots",
        list(
          self
            .roots
            .iter()
            .map(BranchRoot::encode)
            .collect::<Result<_, _>>()?,
        ),
      );
    let bytes = canonical_bytes(map.build())?;
    ensure(bytes.len() <= MAX_HEAD, || {
      format!("catalog head is larger than {MAX_HEAD} bytes")
    })?;
    Ok(bytes)
  }

  /// Decodes a head; see [`CatalogHead::verify`].
  pub fn decode(bytes: &[u8]) -> Result<Self, CatalogError> {
    ensure(bytes.len() <= MAX_HEAD, || {
      format!("catalog head is larger than {MAX_HEAD} bytes")
    })?;
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    check_format(&mut fields)?;
    fn items<T>(
      fields: &mut Fields,
      key: &str,
      decode: fn(&[u8]) -> Result<T, CatalogError>,
    ) -> Result<Vec<T>, CatalogError> {
      fields
        .array(key)?
        .into_iter()
        .map(|v| decode(&as_bytes(v, key)?))
        .collect()
    }
    let head = Self {
      genesis: Genesis::decode(&fields.bytes("genesis")?)?,
      headers: items(&mut fields, "headers", Header::decode)?,
      resets: items(&mut fields, "resets", Reset::decode)?,
      roots: items(&mut fields, "roots", BranchRoot::decode)?,
    };
    closed(fields, "catalog head")?;
    Ok(head)
  }
}
