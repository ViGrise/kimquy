//! Node sources and stores: in memory and as plain files in a folder.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::NodeHash;
use crate::CatalogError;

/// Where tree nodes are read from: a local store or a peer.
pub trait NodeSource {
  /// The encoded node with `hash`, if this source has it.
  fn node(&self, hash: &NodeHash) -> Result<Option<Vec<u8>>, CatalogError>;
}

/// A node source that also keeps nodes.
pub trait NodeStore: NodeSource {
  /// Keeps an encoded node under its hash.
  fn put_node(&mut self, hash: NodeHash, bytes: Vec<u8>) -> Result<(), CatalogError>;

  /// Whether the store has the node with `hash`.
  fn has_node(&self, hash: &NodeHash) -> Result<bool, CatalogError> {
    Ok(self.node(hash)?.is_some())
  }
}

/// Tree nodes kept in memory.
#[derive(Debug, Default, Clone)]
pub struct MemoryNodes(HashMap<NodeHash, Vec<u8>>);

impl MemoryNodes {
  /// An empty store.
  pub fn new() -> Self {
    Self::default()
  }

  /// Number of nodes held.
  pub fn len(&self) -> usize {
    self.0.len()
  }

  /// Whether no node is held.
  pub fn is_empty(&self) -> bool {
    self.0.is_empty()
  }
}

impl NodeSource for MemoryNodes {
  fn node(&self, hash: &NodeHash) -> Result<Option<Vec<u8>>, CatalogError> {
    Ok(self.0.get(hash).cloned())
  }
}

impl NodeStore for MemoryNodes {
  fn put_node(&mut self, hash: NodeHash, bytes: Vec<u8>) -> Result<(), CatalogError> {
    self.0.insert(hash, bytes);
    Ok(())
  }

  fn has_node(&self, hash: &NodeHash) -> Result<bool, CatalogError> {
    Ok(self.0.contains_key(hash))
  }
}

/// Tree nodes kept as plain files named by their hash, under
/// `<folder>/<first two hex digits>/<hash>`. Nodes are content-addressed, so
/// catalogs that share a node keep one file. A file is written under a
/// temporary name and renamed, so a crash never leaves a partial node.
#[derive(Debug, Clone)]
pub struct FolderNodes {
  folder: PathBuf,
}

impl FolderNodes {
  /// Keeps nodes under `folder`, creating it when missing.
  pub fn open(folder: &Path) -> Result<Self, CatalogError> {
    fs::create_dir_all(folder).map_err(|e| io_error(folder, e))?;
    Ok(Self {
      folder: folder.to_path_buf(),
    })
  }

  fn path(&self, hash: &NodeHash) -> PathBuf {
    let name = hash.to_string();
    self.folder.join(&name[..2]).join(name)
  }
}

impl NodeSource for FolderNodes {
  fn node(&self, hash: &NodeHash) -> Result<Option<Vec<u8>>, CatalogError> {
    let path = self.path(hash);
    match fs::read(&path) {
      Ok(bytes) => Ok(Some(bytes)),
      Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
      Err(e) => Err(io_error(&path, e)),
    }
  }
}

impl NodeStore for FolderNodes {
  fn put_node(&mut self, hash: NodeHash, bytes: Vec<u8>) -> Result<(), CatalogError> {
    let path = self.path(&hash);
    if path.exists() {
      return Ok(());
    }
    let dir = path.parent().unwrap_or(&self.folder);
    fs::create_dir_all(dir).map_err(|e| io_error(dir, e))?;
    let temp = path.with_extension("kimquy-tmp");
    let write = || -> io::Result<()> {
      let mut file = fs::File::create(&temp)?;
      file.write_all(&bytes)?;
      file.sync_all()?;
      fs::rename(&temp, &path)
    };
    write().map_err(|e| io_error(&path, e))
  }

  fn has_node(&self, hash: &NodeHash) -> Result<bool, CatalogError> {
    Ok(self.path(hash).exists())
  }
}

fn io_error(path: &Path, e: io::Error) -> CatalogError {
  CatalogError::Io(format!("{}: {e}", path.display()))
}
