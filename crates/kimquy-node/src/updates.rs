//! Locked catalogs: where `updates.lock` is on, a node holds and reads only the
//! files a catalog listed when its operator last approved it. Files the
//! catalog lists since then wait; removals apply at once (runtime invariant
//! 4).
//!
//! What was approved is kept as the roots of the records trees of that
//! version, whose nodes the store has, and the files approved one by one. It
//! does not depend on the times in the records, which a publisher sets.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ciborium::Value;
use kimquy_catalog::tree::{self, NodeHash};
use kimquy_catalog::{CatalogId, CatalogKind, MergedView, Record, VerifiedCatalog};
use kimquy_content::cbor::{Fields, MapBuilder, as_hash, canonical_bytes, decode_canonical};
use kimquy_content::{ContentId, replace_file_synced};

use crate::{Catalogs, NodeConfig, NodeError, ownership};

/// Files a [`Waiting`] names. The rest are counted.
pub const WAITING_LISTED: usize = 100;
/// Version of the file that keeps what was approved.
const FORMAT: u64 = 1;

/// The files of a locked catalog that wait for approval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
  /// The catalog.
  pub catalog: CatalogId,
  /// Names the version of the catalog this describes, so an approval covers
  /// what was looked at.
  pub version: [u8; 32],
  /// How many files wait.
  pub total: u64,
  /// The first of them by path, at most [`WAITING_LISTED`].
  pub files: Vec<WaitingFile>,
}

/// A file that waits for approval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingFile {
  /// The file.
  pub content: ContentId,
  /// Its path in the catalog.
  pub path: String,
  /// Its title.
  pub title: String,
  /// Its license id.
  pub license: String,
  /// Its size in bytes.
  pub size: u64,
  /// The path of the file its publisher says it is a new version of, when
  /// the catalog lists that file or listed it when it was approved.
  pub replaces: Option<String>,
}

/// What an operator approved of a catalog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Approved {
  /// Roots of the records trees, in ascending order.
  records: Vec<NodeHash>,
  /// Files approved one by one, in ascending order.
  files: Vec<ContentId>,
}

/// The approvals kept in a store folder.
#[derive(Debug, Clone)]
pub(crate) struct Updates {
  store: PathBuf,
  catalogs: Catalogs,
}

impl Updates {
  pub(crate) fn new(store: &Path, catalogs: Catalogs) -> Self {
    Self {
      store: store.to_path_buf(),
      catalogs,
    }
  }

  fn path(&self, catalog: &CatalogId) -> PathBuf {
    let approved = self.store.join("catalogs").join("approved");
    approved.join(catalog.to_string())
  }

  fn load(&self, catalog: &CatalogId) -> Result<Option<Approved>, NodeError> {
    let bytes = match fs::read(self.path(catalog)) {
      Ok(bytes) => bytes,
      Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
      Err(e) => return Err(e.into()),
    };
    decode(&bytes).map(Some).map_err(|e| {
      NodeError::Unavailable(format!(
        "cannot read what was approved of catalog {catalog} ({e}); kimquy catalog approve writes it again"
      ))
    })
  }

  fn save(&self, catalog: &CatalogId, approved: &Approved) -> Result<(), NodeError> {
    let path = self.path(catalog);
    if let Some(folder) = path.parent() {
      fs::create_dir_all(folder)?;
    }
    Ok(replace_file_synced(&path, &encode(approved)?)?)
  }

  /// The roots of the records trees of the kept version of `catalog`, in
  /// ascending order; `None` for a catalog this node does not lock: one it
  /// signs, one that lists no files or one the node does not know.
  fn current(&self, catalog: &CatalogId) -> Result<Option<Vec<NodeHash>>, NodeError> {
    let Some(head) = self.catalogs.head(catalog)? else {
      return Ok(None);
    };
    let (verified, roots) = head.verify()?;
    if verified.header.kind != CatalogKind::Content
      || ownership::find_key(&self.store, &verified)?.is_some()
    {
      return Ok(None);
    }
    let mut records: Vec<NodeHash> = roots.iter().map(|root| root.records).collect();
    records.sort();
    records.dedup();
    Ok(Some(records))
  }

  /// Takes the kept version of `catalog` as approved where nothing was
  /// approved yet or the catalog is not locked, so a lock starts from what
  /// the node knew.
  pub(crate) fn begin(&self, config: &NodeConfig, catalog: CatalogId) -> Result<(), NodeError> {
    let Some(records) = self.current(&catalog)? else {
      return Ok(());
    };
    let locked = config.enabled("updates.lock", catalog)?;
    if locked && self.path(&catalog).exists() {
      return Ok(());
    }
    let approved = Approved {
      records,
      files: Vec::new(),
    };
    if self.load(&catalog).ok().flatten().as_ref() != Some(&approved) {
      self.save(&catalog, &approved)?;
    }
    Ok(())
  }

  /// The files of `catalog` that may be held and read, `None` when all may.
  fn approved(
    &self,
    config: &NodeConfig,
    catalog: CatalogId,
  ) -> Result<Option<HashSet<[u8; 32]>>, NodeError> {
    if !config.enabled("updates.lock", catalog)? {
      return Ok(None);
    }
    let Some(current) = self.current(&catalog)? else {
      return Ok(None);
    };
    let Some(approved) = self.load(&catalog)? else {
      self.begin(config, catalog)?;
      return Ok(None);
    };
    if approved.records == current {
      return Ok(None);
    }
    let mut files: HashSet<[u8; 32]> = approved.files.iter().map(|file| file.0).collect();
    let nodes = self.catalogs.nodes();
    for root in &approved.records {
      tree::for_each(&nodes, root, |key, _| {
        files.insert(*key);
        Ok(())
      })?;
    }
    Ok(Some(files))
  }

  /// The view of [`Catalogs::view`] without the files that wait.
  pub(crate) fn view(
    &self,
    config: &NodeConfig,
    catalog: CatalogId,
  ) -> Result<Option<(VerifiedCatalog, MergedView<Record>)>, NodeError> {
    let Some((verified, mut view)) = self.catalogs.view::<Record>(&catalog)? else {
      return Ok(None);
    };
    if let Some(approved) = self.approved(config, catalog)? {
      view.retain(|key| approved.contains(key));
    }
    Ok(Some((verified, view)))
  }

  /// Bytes that change when what [`Updates::view`] leaves out of one version
  /// of `catalog` does.
  pub(crate) fn state(&self, config: &NodeConfig, catalog: CatalogId) -> Vec<u8> {
    match config.enabled("updates.lock", catalog) {
      Ok(true) => fs::read(self.path(&catalog)).unwrap_or_default(),
      _ => Vec::new(),
    }
  }

  /// The files of `catalog` that wait for approval.
  pub(crate) fn waiting(
    &self,
    config: &NodeConfig,
    catalog: CatalogId,
  ) -> Result<Waiting, NodeError> {
    let version = version(&self.current(&catalog)?.unwrap_or_default());
    let mut files = self.waiting_records(config, catalog)?;
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let total = files.len() as u64;
    files.truncate(WAITING_LISTED);
    Ok(Waiting {
      catalog,
      version,
      total,
      files,
    })
  }

  fn waiting_records(
    &self,
    config: &NodeConfig,
    catalog: CatalogId,
  ) -> Result<Vec<WaitingFile>, NodeError> {
    let Some(approved) = self.approved(config, catalog)? else {
      return Ok(Vec::new());
    };
    let Some((_, view)) = self.catalogs.view::<Record>(&catalog)? else {
      return Ok(Vec::new());
    };
    let roots = self.load(&catalog)?.unwrap_or_default().records;
    let path_of = |content: &ContentId| -> Result<Option<String>, NodeError> {
      match view.get(&content.0) {
        Some(visible) => Ok(Some(visible.entry.path.clone())),
        None => self.approved_path(&roots, content),
      }
    };
    view
      .iter()
      .filter(|(key, _)| !approved.contains(*key))
      .map(|(_, visible)| {
        let record = &visible.entry;
        let replaces = record.replaces.as_ref().map(path_of).transpose()?;
        Ok(WaitingFile {
          content: record.content_id,
          path: record.path.clone(),
          title: record.title.clone(),
          license: record.license.id().to_string(),
          size: record.size,
          replaces: replaces.flatten(),
        })
      })
      .collect()
  }

  /// The path of `content` in the approved version with these records trees,
  /// which still have a file that was removed since.
  fn approved_path(
    &self,
    roots: &[NodeHash],
    content: &ContentId,
  ) -> Result<Option<String>, NodeError> {
    let nodes = self.catalogs.nodes();
    for root in roots {
      if let Some(record) = tree::get(&nodes, root, &content.0)? {
        return Ok(Some(Record::decode(&record)?.path));
      }
    }
    Ok(None)
  }

  /// Approves the files of `catalog` that wait: those in `only`, or all of
  /// them when it is empty. With `looked_at`, only while the catalog is at
  /// that version. Returns how many were approved.
  pub(crate) fn approve(
    &self,
    config: &NodeConfig,
    catalog: CatalogId,
    looked_at: Option<[u8; 32]>,
    only: &[ContentId],
  ) -> Result<u64, NodeError> {
    let Some(records) = self.current(&catalog)? else {
      return Err(NodeError::Refused(format!(
        "catalog {catalog} has nothing to approve: this node does not know it, publishes in it, or it lists no files"
      )));
    };
    if looked_at.is_some_and(|looked_at| looked_at != version(&records)) {
      return Err(NodeError::Refused(
        "the catalog changed since you looked at it; look at the files that wait again".into(),
      ));
    }
    if only.is_empty() {
      // A damaged approval is replaced, so counting may fail.
      let waiting = self.waiting_records(config, catalog).unwrap_or_default();
      self.save(
        &catalog,
        &Approved {
          records,
          files: Vec::new(),
        },
      )?;
      return Ok(waiting.len() as u64);
    }
    let waiting: HashSet<ContentId> = self
      .waiting_records(config, catalog)?
      .into_iter()
      .map(|file| file.content)
      .collect();
    if let Some(other) = only.iter().find(|file| !waiting.contains(file)) {
      return Err(NodeError::Refused(format!(
        "{other} does not wait for approval in catalog {catalog}"
      )));
    }
    let mut approved = self.load(&catalog)?.unwrap_or_default();
    let before = approved.files.len();
    approved.files.extend(only);
    approved.files.sort_by_key(|file| file.0);
    approved.files.dedup();
    let added = approved.files.len() - before;
    self.save(&catalog, &approved)?;
    Ok(added as u64)
  }
}

/// Names a version of a catalog's records.
fn version(records: &[NodeHash]) -> [u8; 32] {
  let mut hasher = blake3::Hasher::new();
  for root in records {
    hasher.update(&root.0);
  }
  *hasher.finalize().as_bytes()
}

fn encode(approved: &Approved) -> Result<Vec<u8>, NodeError> {
  let hashes = |all: Vec<[u8; 32]>| {
    Value::Array(
      all
        .into_iter()
        .map(|hash| Value::Bytes(hash.to_vec()))
        .collect(),
    )
  };
  let map = MapBuilder::new()
    .uint("format", FORMAT)
    .value(
      "records",
      hashes(approved.records.iter().map(|r| r.0).collect()),
    )
    .value(
      "files",
      hashes(approved.files.iter().map(|f| f.0).collect()),
    );
  canonical_bytes(map.build()).map_err(|e| NodeError::Unavailable(e.to_string()))
}

fn decode(bytes: &[u8]) -> Result<Approved, kimquy_content::cbor::CborError> {
  let mut fields = Fields::new(decode_canonical(bytes)?)?;
  let hashes = |values: Vec<Value>| -> Result<Vec<[u8; 32]>, _> {
    values.into_iter().map(|v| as_hash(v, "a hash")).collect()
  };
  let _format = fields.uint("format")?;
  let approved = Approved {
    records: hashes(fields.array("records")?)?
      .into_iter()
      .map(NodeHash)
      .collect(),
    files: hashes(fields.array("files")?)?
      .into_iter()
      .map(ContentId)
      .collect(),
  };
  fields.finish()?;
  Ok(approved)
}
