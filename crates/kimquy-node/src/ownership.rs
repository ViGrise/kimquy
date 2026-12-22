//! The keys of the catalogs a node publishes: creating a catalog, handing it
//! to a new owner key, and taking it back with its recovery key.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use kimquy_catalog::{
  BranchRoot, CatalogHead, CatalogId, Genesis, Header, HeaderChain, PublicKey, PublisherParams,
  Reset, SECRET_KEY_LEN, Signer, SigningKey, Successor, VerifiedCatalog,
};

use crate::publish::now;
use crate::{Catalogs, NodeError};

/// Label of the owner key in a catalog's list of signers.
const OWNER_LABEL: &str = "owner";

fn key_folder(store: &Path, catalog: &CatalogId) -> PathBuf {
  store.join("keys").join(catalog.to_string())
}

fn owner_key_path(store: &Path, catalog: &CatalogId) -> PathBuf {
  key_folder(store, catalog).join("owner.key")
}

/// Where a new owner key waits until the catalog names it.
fn next_key_path(store: &Path, catalog: &CatalogId) -> PathBuf {
  key_folder(store, catalog).join("owner-next.key")
}

/// Writes a secret to a new file readable by its owner only.
pub(crate) fn write_secret(path: &Path, secret: &[u8]) -> Result<(), NodeError> {
  if let Some(dir) = path.parent() {
    fs::create_dir_all(dir)?;
  }
  let mut options = fs::OpenOptions::new();
  options.write(true).create_new(true);
  #[cfg(unix)]
  std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
  let mut file = options.open(path)?;
  file.write_all(secret)?;
  file.sync_all()?;
  Ok(())
}

fn read_key(path: &Path) -> Result<SigningKey, NodeError> {
  let bytes: [u8; SECRET_KEY_LEN] = fs::read(path)
    .map_err(|e| NodeError::Config(format!("cannot read the key {}: {e}", path.display())))?
    .try_into()
    .map_err(|_| {
      NodeError::Config(format!(
        "{} is not a catalog key of {SECRET_KEY_LEN} bytes",
        path.display()
      ))
    })?;
  Ok(SigningKey::from_bytes(&bytes)?)
}

/// Whether `store` holds a key that signs `catalog`.
pub(crate) fn holds_key(store: &Path, catalog: &CatalogId) -> bool {
  owner_key_path(store, catalog).exists() || next_key_path(store, catalog).exists()
}

/// The key in `store` that signs a branch of the catalog as `verified` has
/// it. A new owner key whose catalog names it already, but which a stopped
/// node did not move into place, is moved now.
pub(crate) fn signing_key(
  store: &Path,
  verified: &VerifiedCatalog,
) -> Result<SigningKey, NodeError> {
  let signs = |key: &SigningKey| {
    let id = PublicKey::of(key).id();
    verified.header.signer(&id).is_some()
  };
  let (current, next) = (
    owner_key_path(store, &verified.id),
    next_key_path(store, &verified.id),
  );
  if next.exists() {
    let key = read_key(&next)?;
    if signs(&key) {
      fs::rename(&next, &current)?;
      return Ok(key);
    }
  }
  let key = read_key(&current)?;
  if !signs(&key) {
    return Err(NodeError::Refused(format!(
      "the key this node holds no longer signs catalog {}: another owner key took it over",
      verified.id
    )));
  }
  Ok(key)
}

fn verified_head(
  catalogs: &Catalogs,
  catalog: CatalogId,
) -> Result<(CatalogHead, VerifiedCatalog, Vec<BranchRoot>), NodeError> {
  let head = catalogs.head(&catalog)?.ok_or_else(|| {
    NodeError::Unavailable(format!(
      "no head kept for catalog {catalog}; follow it first"
    ))
  })?;
  let (verified, roots) = head.verify()?;
  Ok((head, verified, roots))
}

/// Creates a catalog whose owner key, used as its only signer, stays in
/// `store`, and writes its recovery key to the new file `recovery_out`.
pub(crate) fn create(
  store: &Path,
  catalogs: &Catalogs,
  name: &str,
  contact: &str,
  defaults: PublisherParams,
  recovery_out: &Path,
) -> Result<CatalogId, NodeError> {
  let owner = SigningKey::generate()?;
  let recovery = SigningKey::generate()?;
  let genesis = Genesis {
    owner: PublicKey::of(&owner).id(),
    recovery: PublicKey::of(&recovery).id(),
  };
  let catalog = genesis.id()?;
  let mut header = Header::new(catalog, 1, now(), name, contact);
  header.defaults = defaults;
  header.signers = vec![owner_signer(&owner)];
  let verified = HeaderChain {
    genesis: genesis.clone(),
    headers: vec![header.sign(&owner)?],
    resets: vec![],
  }
  .verify()?;

  write_secret(recovery_out, &recovery.to_bytes())?;
  write_secret(&owner_key_path(store, &catalog), &owner.to_bytes())?;
  catalogs.merge_head(&CatalogHead::new(&verified, genesis, []))?;
  Ok(catalog)
}

/// Hands `catalog` to a new owner key, which takes the place of the old one
/// in `store` and among the signers. What the old key published stays.
pub(crate) fn rotate(
  store: &Path,
  catalogs: &Catalogs,
  catalog: CatalogId,
) -> Result<(), NodeError> {
  let (_, verified, _) = verified_head(catalogs, catalog)?;
  let owner = signing_key(store, &verified)?;
  if PublicKey::of(&owner).id() != verified.owner {
    return Err(NodeError::Refused(format!(
      "this node signs a branch of catalog {catalog} and does not own it"
    )));
  }
  let next = SigningKey::generate()?;
  let seq = verified.header.seq + 1;
  let mut handoff = verified.header.clone();
  handoff.seq = seq;
  handoff.time = now().max(handoff.time);
  handoff.successor = Some(Successor::sign(&next, catalog, seq)?);
  let signers = verified
    .header
    .signers
    .iter()
    .filter(|signer| signer.key != verified.owner)
    .cloned()
    .collect();
  take_over(
    store,
    catalogs,
    &next,
    signers,
    Change::Handoff(Box::new(handoff.sign(&owner)?)),
  )
}

/// Takes `catalog` back with the recovery key in the file `recovery`: a new
/// owner key becomes its only signer and continues from the version of the
/// catalog that `store` holds. The recovery key is spent, and the next one is
/// written to the new file `next_recovery_out`.
pub(crate) fn recover(
  store: &Path,
  catalogs: &Catalogs,
  catalog: CatalogId,
  recovery: &Path,
  next_recovery_out: &Path,
) -> Result<(), NodeError> {
  let (_, verified, _) = verified_head(catalogs, catalog)?;
  let recovery_path = recovery;
  let recovery = read_key(recovery_path)?;
  if PublicKey::of(&recovery).id() != verified.recovery {
    return Err(NodeError::Refused(format!(
      "{} is not the current recovery key of catalog {catalog}: it belongs to another catalog, or it took this one back before",
      recovery_path.display()
    )));
  }
  let owner = SigningKey::generate()?;
  let next_recovery = SigningKey::generate()?;
  let reset = Reset::sign(
    &recovery,
    catalog,
    verified.epoch + 1,
    verified.header.seq,
    PublicKey::of(&owner).id(),
    PublicKey::of(&next_recovery).id(),
    now(),
  )?;
  write_secret(next_recovery_out, &next_recovery.to_bytes())?;
  take_over(store, catalogs, &owner, Vec::new(), Change::Reset(reset))
}

fn owner_signer(owner: &SigningKey) -> Signer {
  Signer {
    key: PublicKey::of(owner).id(),
    label: OWNER_LABEL.into(),
  }
}

/// What gives a catalog a new owner key.
enum Change {
  /// The last header of the old owner key.
  Handoff(Box<Header>),
  /// A reset by the recovery key.
  Reset(Reset),
}

/// Signs the first header of `owner`, which `change` names, with `others` as
/// the further signers, and the branch of the old owner key again as its
/// own. The key is on disk before the catalog names it.
fn take_over(
  store: &Path,
  catalogs: &Catalogs,
  owner: &SigningKey,
  others: Vec<Signer>,
  change: Change,
) -> Result<(), NodeError> {
  let catalog = match &change {
    Change::Handoff(header) => header.catalog,
    Change::Reset(reset) => reset.catalog,
  };
  let (head, before, roots) = verified_head(catalogs, catalog)?;
  let mut chain = HeaderChain {
    genesis: head.genesis.clone(),
    headers: head.headers.clone(),
    resets: head.resets.clone(),
  };
  let mut header = before.header.clone();
  match change {
    Change::Handoff(handoff) => {
      header.seq = handoff.seq + 1;
      chain.headers.push(*handoff);
    }
    Change::Reset(reset) => {
      header.seq = reset.seq + 1;
      header.revoked = Vec::new();
      chain.resets.push(reset);
    }
  }
  header.time = now().max(header.time);
  header.successor = None;
  header.signers = vec![owner_signer(owner)];
  header.signers.extend(others);
  chain.headers.push(header.sign(owner)?);
  let after = chain.verify()?;

  let own = roots
    .iter()
    .find(|root| root.signer.id() == before.owner)
    .map(|root| {
      let trees = (root.records, root.tombstones);
      BranchRoot::sign(owner, catalog, 1, now(), trees)
    })
    .transpose()?;
  let changed = CatalogHead::new(&after, head.genesis, roots.iter().chain(&own));

  let next = next_key_path(store, &catalog);
  match fs::remove_file(&next) {
    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
    _ => {}
  }
  write_secret(&next, &owner.to_bytes())?;
  catalogs.merge_head(&changed)?;
  // The catalog may have changed hands since it was read.
  let (_, kept, _) = verified_head(catalogs, catalog)?;
  signing_key(store, &kept).map(|_| ())
}
