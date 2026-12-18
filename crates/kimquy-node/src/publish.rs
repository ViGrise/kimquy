//! The publish API: creating catalogs and putting files in them, signed and
//! licensed. Content enters the network only this way or through a publish
//! folder (design rule 7).

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use kimquy_catalog::{
  Branch, CatalogHead, CatalogId, Genesis, Header, HeaderChain, License, PublicKey,
  PublisherParams, Record, RemovalReason, Signer, SigningKey, Tombstone,
};
use kimquy_content::ContentId;
use kimquy_erasure::{EncodeOptions, ShardId, ShardSink, encode_file};
use kimquy_store::{Owner, Store};

use crate::{Catalogs, NodeError};

/// What a published file is called and how it may be used.
#[derive(Debug, Clone)]
pub struct FileInfo {
  /// Path and file name in the catalog.
  pub path: String,
  /// Title, for search.
  pub title: String,
  /// MIME type; guessed from the file name when `None`.
  pub media_type: Option<String>,
  /// License. Required.
  pub license: License,
  /// Credit text the license requires.
  pub attribution: Option<String>,
}

fn now() -> u64 {
  SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_or(0, |d| d.as_secs())
}

fn owner_key_path(store: &Path, catalog: &CatalogId) -> PathBuf {
  store
    .join("keys")
    .join(catalog.to_string())
    .join("owner.key")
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
  let bytes: [u8; 32] = fs::read(path)?
    .try_into()
    .map_err(|_| NodeError::Config(format!("{} is not a 32-byte key", path.display())))?;
  Ok(SigningKey::from_bytes(&bytes))
}

/// Creates a catalog whose owner key, used as its only signer, stays in the
/// store folder, and writes its recovery key to `recovery_out`, a new file
/// the operator moves offline. Returns the CatalogID.
pub fn create_catalog(
  store: &Path,
  catalogs: &Catalogs,
  name: &str,
  contact: &str,
  recovery_out: &Path,
) -> Result<CatalogId, NodeError> {
  let owner = SigningKey::from_bytes(&iroh::SecretKey::generate().to_bytes());
  let recovery = SigningKey::from_bytes(&iroh::SecretKey::generate().to_bytes());
  let genesis = Genesis {
    owner: PublicKey::of(&owner),
    recovery_key_hash: PublicKey::of(&recovery).hash(),
  };
  let catalog = genesis.id()?;
  let mut header = Header::new(catalog, 1, now(), name, contact);
  header.signers = vec![Signer {
    key: PublicKey::of(&owner),
    label: "owner".into(),
  }];
  let header = header.sign(&owner)?;
  let verified = HeaderChain {
    genesis: genesis.clone(),
    headers: vec![header],
    resets: vec![],
  }
  .verify()?;

  write_secret(recovery_out, &recovery.to_bytes())?;
  write_secret(&owner_key_path(store, &catalog), &owner.to_bytes())?;
  catalogs.merge_head(&CatalogHead::new(&verified, genesis, []))?;
  Ok(catalog)
}

/// Keeps nothing: encoding a published file only computes its layout, since
/// the node serves shards from the whole file.
struct LayoutOnly;

impl ShardSink for LayoutOnly {
  fn put(&mut self, _: ShardId, _: &[u8]) -> io::Result<()> {
    Ok(())
  }
}

/// Publishes `file` in `catalog`: computes its layout with the default
/// coding parameters, keeps one whole copy in the store, from which the node
/// serves its shards, and signs a new version of the node's branch with the
/// record. Returns the file's ContentID.
pub fn publish_file(
  store_folder: &Path,
  store: &Store,
  catalogs: &Catalogs,
  catalog: CatalogId,
  file: &Path,
  info: FileInfo,
) -> Result<ContentId, NodeError> {
  let signer = read_key(&owner_key_path(store_folder, &catalog))?;
  let scratch = store_folder.join("tmp");
  fs::create_dir_all(&scratch)?;
  let stored_path = scratch.join(format!("publish-{}", now()));
  let encoded = encode_file(
    file,
    &stored_path,
    &EncodeOptions::default(),
    &mut LayoutOnly,
  );
  let _ = fs::remove_file(&stored_path);
  let encoded = encoded.map_err(|e| NodeError::Unavailable(e.to_string()))?;
  let layout = encoded.layout;
  let content_id = layout.content_id();
  let store_error = |e: kimquy_store::StoreError| NodeError::Unavailable(e.to_string());
  let layout_id = store.put_layout(&layout).map_err(store_error)?;
  store
    .pin_whole_file(Owner(catalog.0), content_id, file, Path::new(&info.path))
    .map_err(store_error)?;

  let media_type = info
    .media_type
    .unwrap_or_else(|| guess_media_type(&info.path).into());
  let record = Record {
    content_id,
    layout_id,
    size: layout.original_len(),
    media_type,
    path: info.path,
    title: info.title,
    authors: vec![],
    date: None,
    language: None,
    description: None,
    identifiers: Default::default(),
    sources: vec![],
    license: info.license,
    attribution: info.attribution,
    replication: PublisherParams::default(),
    replaces: None,
    added: 0,
    time: 0,
    extensions: vec![],
  };
  update_branch(catalogs, catalog, &signer, |branch| {
    let mut record = record;
    record.time = change_time(branch, &content_id.0);
    record.added = branch
      .entries()
      .get(&content_id.0)
      .map_or(record.time, |old| old.added);
    branch.add(record)
  })?;
  Ok(content_id)
}

/// Removes a file from `catalog` with a signed tombstone.
pub fn unpublish_file(
  store_folder: &Path,
  catalogs: &Catalogs,
  catalog: CatalogId,
  content: ContentId,
  reason: RemovalReason,
  note: Option<String>,
) -> Result<(), NodeError> {
  let signer = read_key(&owner_key_path(store_folder, &catalog))?;
  let tombstone = Tombstone {
    key: content.0,
    reason,
    note,
    time: 0,
    extensions: vec![],
  };
  update_branch(catalogs, catalog, &signer, |branch| {
    let mut tombstone = tombstone;
    tombstone.time = change_time(branch, &content.0);
    branch.remove(tombstone)
  })
}

/// Loads the signer's current branch, applies `change`, and keeps the head
/// with the new branch version.
fn update_branch(
  catalogs: &Catalogs,
  catalog: CatalogId,
  signer: &SigningKey,
  change: impl FnOnce(&mut Branch) -> Result<(), kimquy_catalog::CatalogError>,
) -> Result<(), NodeError> {
  let head = catalogs
    .head(&catalog)?
    .ok_or_else(|| NodeError::Unavailable(format!("no head kept for catalog {catalog}")))?;
  let (verified, roots) = head.verify()?;
  let key = PublicKey::of(signer);
  let current = roots.iter().find(|r| r.signer == key);
  let mut branch = match current {
    Some(root) => Branch::load(&catalogs.nodes(), root)?,
    None => Branch::new(),
  };
  change(&mut branch)?;
  let seq = current.map_or(1, |r| r.seq + 1);
  let root = branch.commit(&mut catalogs.nodes(), signer, catalog, seq, now())?;
  let others = roots.iter().filter(|r| r.signer != key);
  catalogs.merge_head(&CatalogHead::new(
    &verified,
    head.genesis.clone(),
    others.chain([&root]),
  ))?;
  Ok(())
}

/// The time of a new change to `key`: now, or one second after the key's
/// last change in the branch, so changes made within one second keep their order.
fn change_time(branch: &Branch, key: &[u8; 32]) -> u64 {
  let entry = branch.entries().get(key).map(|r| r.time);
  let tombstone = branch.tombstones().get(key).map(|t| t.time);
  match entry.max(tombstone) {
    Some(last) => now().max(last + 1),
    None => now(),
  }
}

/// A MIME type from a file name's extension.
fn guess_media_type(path: &str) -> &'static str {
  let extension = path
    .rsplit_once('.')
    .map(|(_, e)| e.to_ascii_lowercase())
    .unwrap_or_default();
  match extension.as_str() {
    "txt" | "md" => "text/plain",
    "html" | "htm" => "text/html",
    "pdf" => "application/pdf",
    "epub" => "application/epub+zip",
    "json" => "application/json",
    "xml" => "application/xml",
    "csv" => "text/csv",
    "jpg" | "jpeg" => "image/jpeg",
    "png" => "image/png",
    "svg" => "image/svg+xml",
    "mp3" => "audio/mpeg",
    "ogg" => "audio/ogg",
    "mp4" => "video/mp4",
    "webm" => "video/webm",
    "zip" => "application/zip",
    _ => "application/octet-stream",
  }
}
