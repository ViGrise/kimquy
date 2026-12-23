//! A signer's branch: its records and tombstones trees and the signed root
//! that names one version of them.

use std::collections::BTreeMap;

use kimquy_content::cbor::{Fields, MapBuilder, canonical_bytes, decode_canonical};

use crate::header::{check_format, closed};
use crate::keys::{SIGNATURE_LEN, sign};
use crate::tree::{self, Key, NodeHash, NodeSource, NodeStore};
use crate::{
  CATALOG_FORMAT, CatalogError, CatalogId, PublicKey, Record, SigningKey, Tombstone, ensure,
};
use crate::{Entry, Hex};

const BRANCH_DOMAIN: &str = "kimquy-catalog-branch-v2";
const MAX_BRANCH_ROOT: usize = 8192;

/// One version of a signer's branch, signed by the signer key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchRoot {
  /// The catalog.
  pub catalog: CatalogId,
  /// The signer key that signs this version.
  pub signer: PublicKey,
  /// Branch version; a node keeps the highest that verifies.
  pub seq: u64,
  /// When the version was signed, in seconds since the Unix epoch.
  pub time: u64,
  /// Root of the records tree.
  pub records: NodeHash,
  /// Root of the tombstones tree.
  pub tombstones: NodeHash,
  signature: Vec<u8>,
}

impl BranchRoot {
  /// Signs version `seq` of `signer`'s branch, whose trees have the roots
  /// `records` and `tombstones`.
  pub fn sign(
    signer: &SigningKey,
    catalog: CatalogId,
    seq: u64,
    time: u64,
    (records, tombstones): (NodeHash, NodeHash),
  ) -> Result<Self, CatalogError> {
    let mut root = Self {
      catalog,
      signer: PublicKey::of(signer),
      seq,
      time,
      records,
      tombstones,
      signature: Vec::new(),
    };
    root.signature = sign(signer, BRANCH_DOMAIN, root.unsigned().build())?;
    Ok(root)
  }

  /// Checks the signature against the root's signer field. Whether that key
  /// may publish is checked against the header by [`crate::VerifiedCatalog`].
  pub fn verify_signature(&self) -> Result<(), CatalogError> {
    self
      .signer
      .verify(BRANCH_DOMAIN, self.unsigned().build(), &self.signature)
  }

  /// Encodes the signed root.
  pub fn encode(&self) -> Result<Vec<u8>, CatalogError> {
    ensure(self.signature.len() == SIGNATURE_LEN, || {
      "the branch root is not signed".into()
    })?;
    Ok(canonical_bytes(
      self.unsigned().bytes("signature", &self.signature).build(),
    )?)
  }

  /// The BLAKE3 hash of the encoded root, by which a header names the last
  /// root of a revoked signer.
  pub fn hash(&self) -> Result<[u8; 32], CatalogError> {
    Ok(*blake3::hash(&self.encode()?).as_bytes())
  }

  /// Decodes a signed root; see [`BranchRoot::verify_signature`].
  pub fn decode(bytes: &[u8]) -> Result<Self, CatalogError> {
    ensure(bytes.len() <= MAX_BRANCH_ROOT, || {
      "branch root is too large".into()
    })?;
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    check_format(&mut fields)?;
    let root = Self {
      catalog: CatalogId(fields.hash("catalog")?),
      signer: PublicKey::take(&mut fields, "signer")?,
      seq: fields.uint("seq")?,
      time: fields.uint("time")?,
      records: NodeHash(fields.hash("records")?),
      tombstones: NodeHash(fields.hash("tombstones")?),
      signature: fields.bytes("signature")?,
    };
    closed(fields, "branch root")?;
    ensure(root.seq > 0, || {
      "the first version of a branch is version 1".into()
    })?;
    Ok(root)
  }

  fn unsigned(&self) -> MapBuilder {
    MapBuilder::new()
      .uint("format", CATALOG_FORMAT)
      .bytes("catalog", &self.catalog.0)
      .bytes("signer", self.signer.as_bytes())
      .uint("seq", self.seq)
      .uint("time", self.time)
      .bytes("records", &self.records.0)
      .bytes("tombstones", &self.tombstones.0)
  }
}

/// The entries and tombstones of one branch.
///
/// Times only increase per key within a branch: an entry replaces an older
/// entry, a tombstone removes an older entry, and an entry newer than the
/// tombstone restores it. The tombstone stays, so a node that syncs late
/// still sees the removal and the order of the two.
#[derive(Debug, Clone, PartialEq)]
pub struct Branch<E: Entry = Record> {
  entries: BTreeMap<Key, E>,
  tombstones: BTreeMap<Key, Tombstone>,
}

impl<E: Entry> Default for Branch<E> {
  fn default() -> Self {
    Self {
      entries: BTreeMap::new(),
      tombstones: BTreeMap::new(),
    }
  }
}

impl<E: Entry> Branch<E> {
  /// An empty branch.
  pub fn new() -> Self {
    Self::default()
  }

  /// Reads the branch version named by `root` from `source`.
  pub fn load(source: &impl NodeSource, root: &BranchRoot) -> Result<Self, CatalogError> {
    let mut branch = Self::new();
    tree::for_each(source, &root.records, |key, bytes| {
      let entry = E::decode(bytes)?;
      ensure(entry.key() == *key, || {
        format!("an entry is filed under another {}", E::KEY_NAME)
      })?;
      branch.entries.insert(*key, entry);
      Ok(())
    })?;
    tree::for_each(source, &root.tombstones, |key, bytes| {
      let tombstone = Tombstone::decode(bytes)?;
      ensure(tombstone.key == *key, || {
        format!("a tombstone is filed under another {}", E::KEY_NAME)
      })?;
      branch.tombstones.insert(*key, tombstone);
      Ok(())
    })?;
    Ok(branch)
  }

  /// Adds or replaces an entry, or restores a removed one.
  pub fn add(&mut self, entry: E) -> Result<(), CatalogError> {
    let key = entry.key();
    check_add(&entry, self.entries.get(&key), self.tombstones.get(&key))?;
    self.entries.insert(key, entry);
    Ok(())
  }

  /// Removes an entry from the catalog. The key may come from another
  /// signer's branch: a tombstone in any branch removes it from the merged view.
  pub fn remove(&mut self, tombstone: Tombstone) -> Result<(), CatalogError> {
    let key = tombstone.key;
    check_remove(
      &tombstone,
      self.entries.get(&key),
      self.tombstones.get(&key),
    )?;
    self.entries.remove(&key);
    self.tombstones.insert(key, tombstone);
    Ok(())
  }

  /// Entries of the branch, by key.
  pub fn entries(&self) -> &BTreeMap<Key, E> {
    &self.entries
  }

  /// Tombstones of the branch, by key.
  pub fn tombstones(&self) -> &BTreeMap<Key, Tombstone> {
    &self.tombstones
  }

  /// Writes both trees to `store` and signs version `seq` of the branch.
  pub fn commit(
    &self,
    store: &mut impl NodeStore,
    signer: &SigningKey,
    catalog: CatalogId,
    seq: u64,
    time: u64,
  ) -> Result<BranchRoot, CatalogError> {
    let records = self.entries.iter().map(|(key, e)| Ok((*key, e.encode()?)));
    let records = tree::build(records.collect::<Result<Vec<_>, CatalogError>>()?, store)?;
    let tombstones = self
      .tombstones
      .iter()
      .map(|(key, t)| Ok((*key, t.encode()?)));
    let tombstones = tree::build(tombstones.collect::<Result<Vec<_>, CatalogError>>()?, store)?;
    BranchRoot::sign(signer, catalog, seq, time, (records, tombstones))
  }
}

/// Checks that `entry` is valid and newer than what a branch says of its key.
fn check_add<E: Entry>(
  entry: &E,
  old: Option<&E>,
  tombstone: Option<&Tombstone>,
) -> Result<(), CatalogError> {
  let name = || format!("{} {}", E::KEY_NAME, Hex(&entry.key()));
  if let Some(old) = old.filter(|old| old.time() >= entry.time()) {
    return Err(CatalogError::Conflict(format!(
      "entry for {} is not newer than the one published at {}",
      name(),
      old.time()
    )));
  }
  if let Some(tombstone) = tombstone.filter(|t| t.time >= entry.time()) {
    return Err(CatalogError::Conflict(format!(
      "entry for {} is not newer than its removal at {}",
      name(),
      tombstone.time
    )));
  }
  entry.encode().map(drop)
}

/// Checks that `tombstone` is valid and newer than what a branch says of its
/// key.
fn check_remove<E: Entry>(
  tombstone: &Tombstone,
  old: Option<&E>,
  removed: Option<&Tombstone>,
) -> Result<(), CatalogError> {
  let newest = old.map(E::time).max(removed.map(|t| t.time));
  if let Some(time) = newest.filter(|time| *time >= tombstone.time) {
    return Err(CatalogError::Conflict(format!(
      "removal of {} {} is not newer than its last change at {time}",
      E::KEY_NAME,
      Hex(&tombstone.key)
    )));
  }
  tombstone.encode().map(drop)
}

/// Changes to a branch version, made without loading the branch: what they
/// touch is read from its trees, so a change costs the same in a large
/// catalog as in a small one. The rules on times are those of [`Branch`].
pub struct BranchEdit<'a, S: NodeStore, E: Entry = Record> {
  store: &'a mut S,
  records: NodeHash,
  tombstones: NodeHash,
  /// Entries that differ from the version the edit starts from; `None` for
  /// one removed.
  changed: BTreeMap<Key, Option<E>>,
  removed: BTreeMap<Key, Tombstone>,
}

impl<'a, S: NodeStore, E: Entry> BranchEdit<'a, S, E> {
  /// Starts from the version `root` names, whose trees `store` holds, or
  /// from an empty branch.
  pub fn new(store: &'a mut S, root: Option<&BranchRoot>) -> Result<Self, CatalogError> {
    let (records, tombstones) = match root {
      Some(root) => (root.records, root.tombstones),
      None => {
        let empty = tree::build([], store)?;
        (empty, empty)
      }
    };
    Ok(Self {
      store,
      records,
      tombstones,
      changed: BTreeMap::new(),
      removed: BTreeMap::new(),
    })
  }

  /// The entry with `key`, with the changes made so far.
  pub fn entry(&self, key: &Key) -> Result<Option<E>, CatalogError> {
    if let Some(entry) = self.changed.get(key) {
      return Ok(entry.clone());
    }
    tree::get(&*self.store, &self.records, key)?
      .map(|bytes| E::decode(&bytes))
      .transpose()
  }

  /// The tombstone of `key`, with the changes made so far.
  pub fn tombstone(&self, key: &Key) -> Result<Option<Tombstone>, CatalogError> {
    if let Some(tombstone) = self.removed.get(key) {
      return Ok(Some(tombstone.clone()));
    }
    tree::get(&*self.store, &self.tombstones, key)?
      .map(|bytes| Tombstone::decode(&bytes))
      .transpose()
  }

  /// Adds an entry as [`Branch::add`] does.
  pub fn add(&mut self, entry: E) -> Result<(), CatalogError> {
    let key = entry.key();
    let (old, tombstone) = (self.entry(&key)?, self.tombstone(&key)?);
    check_add(&entry, old.as_ref(), tombstone.as_ref())?;
    self.changed.insert(key, Some(entry));
    Ok(())
  }

  /// Removes an entry as [`Branch::remove`] does.
  pub fn remove(&mut self, tombstone: Tombstone) -> Result<(), CatalogError> {
    let key = tombstone.key;
    let (old, removed) = (self.entry(&key)?, self.tombstone(&key)?);
    check_remove(&tombstone, old.as_ref(), removed.as_ref())?;
    self.changed.insert(key, None);
    self.removed.insert(key, tombstone);
    Ok(())
  }

  /// Writes the changed tree nodes to the store and signs version `seq` of
  /// the branch.
  pub fn commit(
    self,
    signer: &SigningKey,
    catalog: CatalogId,
    seq: u64,
    time: u64,
  ) -> Result<BranchRoot, CatalogError> {
    let entries = self
      .changed
      .iter()
      .map(|(key, entry)| Ok((*key, entry.as_ref().map(E::encode).transpose()?)))
      .collect::<Result<tree::Changes, CatalogError>>()?;
    let records = tree::update(self.store, &self.records, &entries)?;
    let tombstones = self
      .removed
      .iter()
      .map(|(key, tombstone)| Ok((*key, Some(tombstone.encode()?))))
      .collect::<Result<tree::Changes, CatalogError>>()?;
    let tombstones = tree::update(self.store, &self.tombstones, &tombstones)?;
    BranchRoot::sign(signer, catalog, seq, time, (records, tombstones))
  }
}
