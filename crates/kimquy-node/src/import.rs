//! Offline import: taking files from a folder or drive that a catalog the
//! node holds lists, for networks that are cut off (`docs/sources.md`,
//! "Built-in sources").

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kimquy_catalog::{CatalogId, PublisherParams, Record};
use kimquy_content::ContentId;
use kimquy_erasure::encode_file;
use kimquy_store::{Owner, Store};

use crate::publish::{LayoutOnly, encode_options};
use crate::updates::Updates;
use crate::{Blocklist, Catalogs, NodeConfig, NodeError};

/// What an import took.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Imported {
  /// Files whose size matched a listed file and were hashed.
  pub hashed: u64,
  /// Files taken into the store as whole files.
  pub imported: u64,
  /// Listed files whose layout, computed here, differs from the catalog's,
  /// because the encoder differs; they are left out.
  pub mismatched: u64,
  /// Files and folders that could not be read, such as those of another user.
  pub unreadable: u64,
}

/// A listed file an import may take.
struct Wanted {
  catalog: CatalogId,
  record: Record,
  params: PublisherParams,
}

/// Takes files into the store of one store folder.
#[derive(Clone)]
pub struct Importer {
  folder: PathBuf,
  store: Arc<Store>,
  catalogs: Catalogs,
  config: NodeConfig,
}

fn store_error(e: kimquy_store::StoreError) -> NodeError {
  NodeError::Unavailable(e.to_string())
}

impl Importer {
  /// An importer for the store folder `folder`, its store and catalogs, and
  /// the node's configuration.
  pub fn new(folder: &Path, store: Arc<Store>, catalogs: Catalogs, config: NodeConfig) -> Self {
    Self {
      folder: folder.to_path_buf(),
      store,
      catalogs,
      config,
    }
  }

  /// Reads every file under `dir`, without following symbolic links, and
  /// keeps as a whole file each one that a content catalog the node holds
  /// with a quota lists under a license `licenses.allow` accepts. Only files
  /// whose size matches a listed file are hashed. The layout record comes
  /// from the store, or is computed with the catalog's parameters and kept
  /// only when it matches the record's LayoutID, so import needs no network.
  pub fn import(&self, dir: &Path) -> Result<Imported, NodeError> {
    let mut report = Imported::default();
    let blocklist = Blocklist::load(&self.config, &self.catalogs)?;
    let mut wanted = self.wanted()?;
    for candidates in wanted.values_mut() {
      candidates.retain(|w| !blocklist.contains(&w.record.content_id));
    }
    let skip = fs::canonicalize(&self.folder).ok();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
      if fs::canonicalize(&folder).ok() == skip {
        continue;
      }
      let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(e) if folder == dir => return Err(e.into()),
        Err(_) => {
          report.unreadable += 1;
          continue;
        }
      };
      for entry in entries {
        let Ok((entry, kind)) = entry.and_then(|entry| entry.file_type().map(|kind| (entry, kind)))
        else {
          report.unreadable += 1;
          continue;
        };
        if kind.is_dir() {
          folders.push(entry.path());
          continue;
        }
        if !kind.is_file() {
          continue;
        }
        let Ok(length) = entry.metadata().map(|meta| meta.len()) else {
          report.unreadable += 1;
          continue;
        };
        let Some(candidates) = wanted.get(&length) else {
          continue;
        };
        let Ok(hash) = hash_file(&entry.path()) else {
          report.unreadable += 1;
          continue;
        };
        report.hashed += 1;
        let content = ContentId(hash);
        for want in candidates.iter().filter(|w| w.record.content_id == content) {
          if self.take(want, &entry.path())? {
            report.imported += 1;
          } else {
            report.mismatched += 1;
          }
        }
      }
    }
    Ok(report)
  }

  /// Files the node may take, by size.
  fn wanted(&self) -> Result<HashMap<u64, Vec<Wanted>>, NodeError> {
    let mut wanted: HashMap<u64, Vec<Wanted>> = HashMap::new();
    let updates = Updates::new(&self.folder, self.catalogs.clone());
    for catalog in self.catalogs.known()? {
      if self.config.quota(catalog)? == 0 {
        continue;
      }
      let Some((verified, view)) = updates.view(&self.config, catalog)? else {
        continue;
      };
      let header = verified.header;
      for (_, visible) in view.iter() {
        let record = &visible.entry;
        if self.config.allows(catalog, &record.license)?
          && self
            .store
            .whole_file_path(record.content_id)
            .map_err(store_error)?
            .is_none()
        {
          wanted.entry(record.size).or_default().push(Wanted {
            catalog,
            record: record.clone(),
            params: header.defaults.clone(),
          });
        }
      }
    }
    Ok(wanted)
  }

  /// Keeps `file` as the whole file of `want`. Returns false when the
  /// layout computed here differs from the catalog's.
  fn take(&self, want: &Wanted, file: &Path) -> Result<bool, NodeError> {
    let content = want.record.content_id;
    if self.store.layout(content).map_err(store_error)?.is_none() {
      let scratch = self.folder.join("tmp");
      fs::create_dir_all(&scratch)?;
      let stored = scratch.join(format!("import-{content}"));
      let encoded = encode_file(
        file,
        &stored,
        &encode_options(&want.params),
        &mut LayoutOnly::default(),
      );
      let _ = fs::remove_file(&stored);
      let layout = encoded
        .map_err(|e| NodeError::Unavailable(e.to_string()))?
        .layout;
      if layout.id().ok() != Some(want.record.layout_id) {
        return Ok(false);
      }
      self.store.put_layout(&layout).map_err(store_error)?;
    }
    self
      .store
      .pin_whole_file(
        Owner(want.catalog.0),
        content,
        file,
        Path::new(&want.record.path),
      )
      .map_err(store_error)?;
    Ok(true)
  }
}

fn hash_file(path: &Path) -> Result<[u8; 32], NodeError> {
  let mut hasher = blake3::Hasher::new();
  let mut file = fs::File::open(path)?;
  let mut buffer = vec![0; 1 << 16];
  loop {
    let n = file.read(&mut buffer)?;
    if n == 0 {
      break;
    }
    hasher.update(&buffer[..n]);
  }
  Ok(*hasher.finalize().as_bytes())
}
