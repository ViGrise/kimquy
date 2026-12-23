//! The keys of the catalogs a node publishes: creating a catalog, and giving it
//! a new owner key on this node or another one, which its recovery key signs.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use kimquy_catalog::{
  BranchRoot, CatalogError, CatalogHead, CatalogId, CatalogKind, Genesis, Header, HeaderChain,
  Kept, KeyId, OwnerRequest, PublicKey, PublisherParams, Reset, Revoked, SECRET_KEY_LEN, Signer,
  SigningKey, VerifiedCatalog,
};

use crate::publish::now;
use crate::{Catalogs, Given, NewRecovery, NodeError, keys};

/// Label of the owner key in a catalog's list of signers.
const OWNER_LABEL: &str = "owner";

/// Folder of the catalog keys under the store folder.
pub(crate) const KEYS_FOLDER: &str = "keys";

pub(crate) fn key_folder(store: &Path, catalog: &CatalogId) -> PathBuf {
  store.join(KEYS_FOLDER).join(catalog.to_string())
}

/// Whether `store` holds any key for `catalog`.
pub(crate) fn has_keys(store: &Path, catalog: &CatalogId) -> bool {
  key_folder(store, catalog).is_dir()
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

/// The KeyID of a key in `store` that `catalog` does not name, and whether it
/// was made to ask the owner for a place in the catalog.
pub(crate) fn unnamed_key(
  store: &Path,
  catalog: &CatalogId,
) -> Result<Option<(KeyId, bool)>, NodeError> {
  for (path, asking) in [
    (next_key_path(store, catalog), true),
    (signer_key_path(store, catalog), true),
    (owner_key_path(store, catalog), false),
  ] {
    if path.exists() {
      return Ok(Some((PublicKey::of(&read_key(&path)?).id(), asking)));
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

/// A recovery key that a catalog is about to name.
struct Recovery<'a> {
  id: KeyId,
  /// The key and its new file, when this node made it.
  made: Option<(SigningKey, &'a Path)>,
  shown: bool,
}

impl<'a> Recovery<'a> {
  fn prepare(store: &Path, wanted: &'a NewRecovery) -> Result<Self, NodeError> {
    Ok(match wanted {
      NewRecovery::File(file) => {
        let key = SigningKey::generate()?;
        Self {
          id: PublicKey::of(&key).id(),
          made: Some((key, file)),
          shown: false,
        }
      }
      NewRecovery::Held { key, shown } => {
        keys::refuse_key_of_store(store, key)?;
        Self {
          id: *key,
          made: None,
          shown: *shown,
        }
      }
    })
  }

  /// Writes a key this node made to its file.
  fn write(&self) -> Result<(), NodeError> {
    match &self.made {
      Some((key, file)) => write_secret(file, &key.to_bytes()),
      None => Ok(()),
    }
  }

  /// Notes what is known of the key once the catalog names it.
  fn note(&self, store: &Path, catalog: &CatalogId) {
    let file = self.made.as_ref().map(|(_, file)| *file);
    keys::note_recovery_key(store, catalog, self.id, file, self.shown);
  }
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
/// `store`, and gives it the recovery key `recovery`.
pub(crate) fn create(
  store: &Path,
  catalogs: &Catalogs,
  kind: CatalogKind,
  name: &str,
  contact: &str,
  defaults: PublisherParams,
  recovery: &NewRecovery,
) -> Result<CatalogId, NodeError> {
  let owner = SigningKey::generate()?;
  let recovery = Recovery::prepare(store, recovery)?;
  let genesis = Genesis {
    owner: PublicKey::of(&owner).id(),
    recovery: recovery.id,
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

  recovery.write()?;
  write_secret(&owner_key_path(store, &catalog), &owner.to_bytes())?;
  recovery.note(store, &catalog);
  catalogs.merge_head(&CatalogHead::new(&verified, genesis, []))?;
  Ok(catalog)
}

/// Asks to own `catalog`: returns the KeyID of the key that asks, which waits
/// in `store`, and what the owner needs to hand the catalog over.
/// `next_recovery` is the recovery key that counts after the handover. The
/// request holds for the version of the catalog that `store` has.
pub(crate) fn request(
  store: &Path,
  catalogs: &Catalogs,
  catalog: CatalogId,
  next_recovery: &NewRecovery,
) -> Result<(KeyId, Vec<u8>), NodeError> {
  let (_, verified, roots) = verified_head(catalogs, catalog)?;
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
  let asking = PublicKey::of(&key).id();
  let header = handed_over(&verified, &roots, asking)?.sign(&key)?;
  let next_recovery = Recovery::prepare(store, next_recovery)?;
  unspent(next_recovery.id, &verified)?;
  let request = OwnerRequest::sign(&key, verified.epoch + 1, next_recovery.id, header)?.encode()?;
  next_recovery.write()?;
  next_recovery.note(store, &catalog);
  Ok((asking, request))
}

/// Writes a request for the owner of a catalog to the new file `out`. It holds
/// no secret.
pub(crate) fn write_request(out: &Path, request: &[u8]) -> io::Result<()> {
  let mut file = fs::OpenOptions::new()
    .write(true)
    .create_new(true)
    .open(out)?;
  file.write_all(request)
}

/// Refuses the recovery key in effect as the next one: whoever has a copy of
/// it, such as the owner before, could take the catalog back.
fn unspent(next: KeyId, verified: &VerifiedCatalog) -> Result<(), NodeError> {
  if next == verified.recovery {
    return Err(NodeError::Refused(
      "this is the recovery key the catalog has now, and a recovery key works once: take another"
        .into(),
    ));
  }
  Ok(())
}
/// The first header of the new owner `next` of the catalog as `verified` has
/// it: `next` may publish, and the key of the former owner may not, whose
/// files stay.
fn handed_over(
  verified: &VerifiedCatalog,
  roots: &[BranchRoot],
  next: KeyId,
) -> Result<Header, NodeError> {
  let mut header = verified.header.clone();
  header.seq += 1;
  header.time = now().max(header.time);
  header
    .signers
    .retain(|signer| signer.key != verified.owner && signer.key != next);
  header.signers.insert(
    0,
    Signer {
      key: next,
      label: OWNER_LABEL.into(),
    },
  );
  header.revoked.push(Revoked {
    key: verified.owner,
    kept: kept_root(roots, &verified.owner)?,
  });
  name_kept_roots(&mut header, roots)?;
  Ok(header)
}

/// What stays of the branch of `key` when it may publish no more: the root it
/// has among `roots`.
pub(crate) fn kept_root(roots: &[BranchRoot], key: &KeyId) -> Result<Kept, CatalogError> {
  let root = roots.iter().find(|root| root.signer.id() == *key);
  root.map_or(Ok(Kept::Nothing), |root| Ok(Kept::Root(root.hash()?)))
}

/// Names the one root that stays of each revoked signer, which a header of
/// format 2 gives as a range of versions.
pub(crate) fn name_kept_roots(
  header: &mut Header,
  roots: &[BranchRoot],
) -> Result<(), CatalogError> {
  for revoked in &mut header.revoked {
    if matches!(revoked.kept, Kept::UpTo(_)) {
      revoked.kept = kept_root(roots, &revoked.key)?;
    }
  }
  Ok(())
}

/// Reads the recovery key `given`, which must be the one in effect.
pub(crate) fn recovery_key(
  given: &Given,
  verified: &VerifiedCatalog,
) -> Result<SigningKey, NodeError> {
  let key = given.key()?;
  if PublicKey::of(&key).id() != verified.recovery {
    return Err(NodeError::Refused(format!(
      "{given} is not the current recovery key of catalog {}: it belongs to another catalog, or it gave this one a new owner before",
      verified.id
    )));
  }
  Ok(key)
}

/// Hands `catalog` to the node that made the request in the file `request`,
/// whose key must be `key`, and spends the recovery key
/// `recovery` on it. The new owner holds the next one.
pub(crate) fn transfer(
  store: &Path,
  catalogs: &Catalogs,
  catalog: CatalogId,
  request: &Given,
  key: KeyId,
  recovery: &Given,
) -> Result<(), NodeError> {
  let (head, verified, roots) = verified_head(catalogs, catalog)?;
  owner_key(store, &verified)?;
  let recovery = recovery_key(recovery, &verified)?;
  let request = OwnerRequest::decode(&request.read()?)?;
  unspent(request.next_recovery, &verified)?;
  if request.header.catalog != catalog {
    return Err(NodeError::Refused(format!(
      "the request is for catalog {}",
      request.header.catalog
    )));
  }
  let asked = request.header.owner.id();
  if asked != key {
    return Err(NodeError::Refused(format!(
      "the request is of the key {asked}, not {key}: compare it with the person who takes the catalog"
    )));
  }
  let expected = handed_over(&verified, &roots, asked)?;
  if request.epoch != verified.epoch + 1 || !request.header.says_the_same(&expected)? {
    return Err(NodeError::Refused(
      "the catalog changed since the request was made; once the other node has the current version, it makes a new one".into(),
    ));
  }
  let reset = Reset::sign(
    &recovery,
    catalog,
    request.epoch,
    verified.header.seq,
    asked,
    request.next_recovery,
    now(),
  )?;
  name_owner(catalogs, head, reset, request.header, &roots)
}

/// Gives `catalog` a new owner key on this node with the recovery key in the
/// file `recovery`: it takes the place of the old one and continues from the
/// version of the catalog that `store` holds, with its other signers. The
/// recovery key is spent, and `next_recovery` is the next one.
pub(crate) fn recover(
  store: &Path,
  catalogs: &Catalogs,
  catalog: CatalogId,
  recovery: &Given,
  next_recovery: &NewRecovery,
) -> Result<(), NodeError> {
  let (head, verified, roots) = verified_head(catalogs, catalog)?;
  let recovery = recovery_key(recovery, &verified)?;
  let owner = SigningKey::generate()?;
  let next_recovery = Recovery::prepare(store, next_recovery)?;
  unspent(next_recovery.id, &verified)?;
  let reset = Reset::sign(
    &recovery,
    catalog,
    verified.epoch + 1,
    verified.header.seq,
    PublicKey::of(&owner).id(),
    next_recovery.id,
    now(),
  )?;
  let mut header = verified.header.clone();
  header.seq = reset.seq + 1;
  header.time = now().max(header.time);
  header.signers.retain(|signer| signer.key != verified.owner);
  header.signers.insert(0, owner_signer(&owner));
  name_kept_roots(&mut header, &roots)?;
  let header = header.sign(&owner)?;
  // The new key signs the branch of the old one again as its own.
  let own = roots
    .iter()
    .find(|root| root.signer.id() == verified.owner)
    .map(|root| {
      let trees = (root.records, root.tombstones);
      BranchRoot::sign(&owner, catalog, 1, now(), trees)
    })
    .transpose()?;
  let roots: Vec<_> = roots.into_iter().chain(own).collect();

  // Both keys are on disk before the catalog names them.
  next_recovery.write()?;
  let next = next_key_path(store, &catalog);
  match fs::remove_file(&next) {
    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
    _ => {}
  }
  write_secret(&next, &owner.to_bytes())?;
  name_owner(catalogs, head, reset, header, &roots)?;
  next_recovery.note(store, &catalog);
  // The catalog may have changed hands since it was read.
  let (_, kept, _) = verified_head(catalogs, catalog)?;
  signing_key(store, &kept).map(|_| ())
}

/// Adds `reset` and `header`, the first of the owner it names, to `head`.
fn name_owner(
  catalogs: &Catalogs,
  head: CatalogHead,
  reset: Reset,
  header: Header,
  roots: &[BranchRoot],
) -> Result<(), NodeError> {
  let mut resets = head.resets;
  resets.push(reset);
  let after = HeaderChain {
    genesis: head.genesis.clone(),
    headers: vec![header],
    resets,
  }
  .verify()?;
  catalogs.merge_head(&CatalogHead::new(&after, head.genesis, roots))?;
  Ok(())
}

fn owner_signer(owner: &SigningKey) -> Signer {
  Signer {
    key: PublicKey::of(owner).id(),
    label: OWNER_LABEL.into(),
  }
}
