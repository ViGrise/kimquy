//! The keys of the catalogs a node publishes: creating a catalog, handing it
//! to a new owner key, and taking it back with its recovery key.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use kimquy_catalog::{
  BranchRoot, CatalogHead, CatalogId, CatalogKind, Genesis, Header, HeaderChain, KeyId,
  OwnerRequest, PublicKey, PublisherParams, Reset, Revoked, SECRET_KEY_LEN, Signer, SigningKey,
  Successor, VerifiedCatalog,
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

/// The key with which this node publishes in a catalog that another node owns.
pub(crate) fn signer_key_path(store: &Path, catalog: &CatalogId) -> PathBuf {
  key_folder(store, catalog).join("signer.key")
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

pub(crate) fn read_key(path: &Path) -> Result<SigningKey, NodeError> {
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

/// A key this node holds that a catalog names as a signer.
pub(crate) struct FoundKey {
  /// The key.
  pub(crate) key: SigningKey,
  /// Whether it is a new owner key that a stopped node did not move into
  /// place.
  waiting: bool,
}

/// The key in `store` that signs a branch of the catalog as `verified` has
/// it, if there is one: its owner key, or the key of a node that its owner
/// lets publish.
pub(crate) fn find_key(
  store: &Path,
  verified: &VerifiedCatalog,
) -> Result<Option<FoundKey>, NodeError> {
  let id = &verified.id;
  for (path, waiting) in [
    (next_key_path(store, id), true),
    (owner_key_path(store, id), false),
    (signer_key_path(store, id), false),
  ] {
    if !path.exists() {
      continue;
    }
    let key = read_key(&path)?;
    if verified.header.signer(&PublicKey::of(&key).id()).is_some() {
      return Ok(Some(FoundKey { key, waiting }));
    }
  }
  Ok(None)
}

/// The key of [`find_key`], in place, or an error that says why this node
/// cannot publish in the catalog.
pub(crate) fn signing_key(
  store: &Path,
  verified: &VerifiedCatalog,
) -> Result<SigningKey, NodeError> {
  let id = &verified.id;
  let Some(found) = find_key(store, verified)? else {
    return Err(NodeError::Refused(format!(
      "this node holds no key that may publish in catalog {id}: its owner adds the key that kimquy signer key prints"
    )));
  };
  if found.waiting {
    fs::rename(next_key_path(store, id), owner_key_path(store, id))?;
  }
  Ok(found.key)
}

/// The owner key of the catalog, when `store` holds it.
pub(crate) fn owner_key(store: &Path, verified: &VerifiedCatalog) -> Result<SigningKey, NodeError> {
  let key = signing_key(store, verified)?;
  if PublicKey::of(&key).id() != verified.owner {
    return Err(NodeError::Refused(format!(
      "this node may publish in catalog {} and does not own it",
      verified.id
    )));
  }
  Ok(key)
}

pub(crate) fn verified_head(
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
  kind: CatalogKind,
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
  header.kind = kind;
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
  let owner = owner_key(store, &verified)?;
  let next = SigningKey::generate()?;
  let seq = verified.header.seq + 1;
  let mut handoff = verified.header.clone();
  handoff.seq = seq;
  handoff.time = now().max(handoff.time);
  handoff.successor = Some(Successor::sign(&next, catalog, seq)?);
  take_over(
    store,
    catalogs,
    &next,
    Change::Handoff(Box::new(handoff.sign(&owner)?)),
  )
}

/// Asks to own `catalog`: writes to the new file `out` what its owner needs
/// to hand it over, and returns the KeyID of the key that asks, which waits in
/// `store`. The request holds for the next version of the header.
pub(crate) fn request(
  store: &Path,
  catalogs: &Catalogs,
  catalog: CatalogId,
  out: &Path,
) -> Result<KeyId, NodeError> {
  let (_, verified, _) = verified_head(catalogs, catalog)?;
  if let Some(found) = find_key(store, &verified)?
    && PublicKey::of(&found.key).id() == verified.owner
  {
    return Err(NodeError::Refused(format!(
      "this node owns catalog {catalog} already"
    )));
  }
  let waiting = next_key_path(store, &catalog);
  // The key is on disk before a request names it, since the owner may hand the
  // catalog to it at once.
  if !waiting.exists() {
    write_secret(&waiting, &SigningKey::generate()?.to_bytes())?;
  }
  let key = read_key(&waiting)?;
  let request = OwnerRequest::sign(&key, catalog, verified.header.seq + 1)?;
  let mut file = fs::OpenOptions::new()
    .write(true)
    .create_new(true)
    .open(out)?;
  file.write_all(&request.encode()?)?;
  Ok(request.successor.key.id())
}

/// Hands `catalog` to the node that made the request in the file `request`,
/// whose key must be `key`. One header names the new owner, lets it publish
/// and stops the key of this node, whose files stay.
pub(crate) fn transfer(
  store: &Path,
  catalogs: &Catalogs,
  catalog: CatalogId,
  request: &Path,
  key: KeyId,
) -> Result<(), NodeError> {
  let (head, verified, roots) = verified_head(catalogs, catalog)?;
  let owner = owner_key(store, &verified)?;
  let request = OwnerRequest::decode(&fs::read(request)?)?;
  if request.catalog != catalog {
    return Err(NodeError::Refused(format!(
      "the request is for catalog {}",
      request.catalog
    )));
  }
  let asked = request.successor.key.id();
  if asked != key {
    return Err(NodeError::Refused(format!(
      "the request is of the key {asked}, not {key}: compare it with the person who takes the catalog"
    )));
  }
  let seq = verified.header.seq + 1;
  if request.seq != seq {
    return Err(NodeError::Refused(
      "the catalog changed since the request was made; once the other node has the current version, it makes a new one".into(),
    ));
  }
  let mut handoff = verified.header.clone();
  handoff.seq = seq;
  handoff.time = now().max(handoff.time);
  handoff
    .signers
    .retain(|signer| signer.key != verified.owner);
  handoff.signers.insert(
    0,
    Signer {
      key: asked,
      label: OWNER_LABEL.into(),
    },
  );
  handoff.revoked.push(Revoked {
    key: verified.owner,
    last_seq: roots
      .iter()
      .find(|root| root.signer.id() == verified.owner)
      .map_or(0, |root| root.seq),
  });
  handoff.successor = Some(request.successor);
  let mut headers = head.headers;
  headers.push(handoff.sign(&owner)?);
  let after = HeaderChain {
    genesis: head.genesis.clone(),
    headers,
    resets: head.resets,
  }
  .verify()?;
  catalogs.merge_head(&CatalogHead::new(&after, head.genesis, &roots))?;
  Ok(())
}

/// Takes `catalog` back with the recovery key in the file `recovery`: a new
/// owner key takes the place of the old one and continues from the version of
/// the catalog that `store` holds, with its other signers. The recovery key is spent, and the next one is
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
  take_over(store, catalogs, &owner, Change::Reset(reset))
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

/// Signs the first header of `owner`, which `change` names and which takes
/// the place of the old owner key among the signers, and the branch of the old
/// owner key again as its own. The key is on disk before the catalog names it.
fn take_over(
  store: &Path,
  catalogs: &Catalogs,
  owner: &SigningKey,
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
      chain.resets.push(reset);
    }
  }
  header.time = now().max(header.time);
  header.successor = None;
  header.signers.retain(|signer| signer.key != before.owner);
  header.signers.insert(0, owner_signer(owner));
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
