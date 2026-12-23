//! The read-only mount: the files of the catalogs a node holds, as ordinary
//! files that are fetched, checked and decoded as they are read (design
//! rule 7).

mod cache;
mod reader;
mod system;
mod tree;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::time::Duration;

use kimquy_catalog::{CatalogId, CatalogKind, Record};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use self::cache::GroupCache;
pub(crate) use self::reader::FileReader;
use self::tree::{MountedFile, Tree};
use crate::{Node, NodeError, lock};

/// Folder under the store folder for the groups mounts have read.
const CACHE_FOLDER: &str = "cache";

/// How often a mount looks for catalogs that changed.
const REFRESH: Duration = Duration::from_secs(15);

/// Where the groups that were read are kept for the next reader.
fn group_cache(node: &Node) -> Result<GroupCache, NodeError> {
  let folder = node.folder().join(CACHE_FOLDER);
  Ok(GroupCache::new(&folder, node.config().mount_cache()?))
}

/// Opens the file `catalog` lists with `record`, to read it without a mount.
/// Blocks on the network, so it is called from a blocking thread.
pub(crate) fn open_file(
  node: &Arc<Node>,
  runtime: &Handle,
  catalog: CatalogId,
  record: &Record,
) -> Result<FileReader, NodeError> {
  let cache = Arc::new(group_cache(node)?);
  FileReader::open(node, runtime, catalog, record, cache)
}

/// The mounts of a running node, by folder.
#[derive(Default)]
pub(crate) struct Mounts {
  mounted: Mutex<HashMap<PathBuf, Mount>>,
}

impl Mounts {
  /// Mounts the node's catalogs on `folder`, an empty folder. Blocks, so it
  /// is called from a blocking thread.
  pub(crate) fn add(&self, node: &Arc<Node>, folder: &Path) -> Result<(), NodeError> {
    let mut mounted = lock(&self.mounted);
    mounted.retain(|_, mount| !mount.ended());
    if mounted.contains_key(folder) {
      return Err(NodeError::Refused(format!(
        "{} is mounted already",
        folder.display()
      )));
    }
    if std::fs::read_dir(folder)?.next().is_some() {
      return Err(NodeError::Refused(format!(
        "{} is not empty",
        folder.display()
      )));
    }
    let mount = Mount::start(node, folder)?;
    mounted.insert(folder.to_path_buf(), mount);
    Ok(())
  }

  /// Unmounts `folder`.
  pub(crate) fn remove(&self, folder: &Path) -> Result<(), NodeError> {
    let mount = lock(&self.mounted).remove(folder);
    match mount {
      Some(_) => Ok(()),
      None => Err(NodeError::Refused(format!(
        "this node has no mount on {}",
        folder.display()
      ))),
    }
  }

  /// Unmounts every folder.
  pub(crate) fn clear(&self) {
    let mounted = std::mem::take(&mut *lock(&self.mounted));
    drop(mounted);
  }
}

/// One mount. Dropping it unmounts the folder.
struct Mount {
  _session: system::Session,
  refresh: JoinHandle<()>,
  files: Arc<Files>,
}

impl Drop for Mount {
  fn drop(&mut self) {
    self.refresh.abort();
  }
}

impl Mount {
  fn start(node: &Arc<Node>, folder: &Path) -> Result<Self, NodeError> {
    let files = Arc::new(Files::new(node)?);
    let session = system::mount(&files, folder)?;
    let refresh = files.runtime.spawn({
      let files = Arc::clone(&files);
      async move {
        loop {
          tokio::time::sleep(REFRESH).await;
          let files = Arc::clone(&files);
          let refreshed = tokio::task::spawn_blocking(move || files.refresh()).await;
          if !matches!(refreshed, Ok(Some(()))) {
            return;
          }
        }
      }
    });
    Ok(Self {
      _session: session,
      refresh,
      files,
    })
  }

  /// Whether the folder was unmounted from outside the node.
  fn ended(&self) -> bool {
    self.files.ended.load(Ordering::Relaxed)
  }
}

/// The files a mount shows, and how it reads them. It holds the node
/// weakly, so a mount never keeps a node from shutting down.
struct Files {
  node: Weak<Node>,
  runtime: Handle,
  tree: RwLock<Arc<Tree>>,
  /// The catalog heads `tree` was built from.
  heads: Mutex<Vec<(CatalogId, Vec<u8>)>>,
  cache: Arc<GroupCache>,
  /// Set when the folder is unmounted, by the node or from outside.
  ended: AtomicBool,
}

impl Files {
  fn new(node: &Arc<Node>) -> Result<Self, NodeError> {
    let files = Self {
      node: Arc::downgrade(node),
      runtime: Handle::current(),
      tree: RwLock::new(Arc::new(Tree::new())),
      heads: Mutex::default(),
      cache: Arc::new(group_cache(node)?),
      ended: AtomicBool::new(false),
    };
    files.load(node)?;
    Ok(files)
  }

  fn tree(&self) -> Arc<Tree> {
    let tree = self.tree.read().unwrap_or_else(|p| p.into_inner());
    Arc::clone(&tree)
  }

  /// Rebuilds the tree when a catalog changed; `None` once the node is gone.
  fn refresh(&self) -> Option<()> {
    // A catalog that cannot be read now is shown as it was.
    let _ = self.load(&*self.node.upgrade()?);
    Some(())
  }

  fn load(&self, node: &Node) -> Result<(), NodeError> {
    let mut heads = Vec::new();
    for catalog in node.held()? {
      if let Some(head) = node.catalogs().head(&catalog)? {
        let mut state = head.encode()?;
        state.extend(node.approval(catalog));
        heads.push((catalog, state));
      }
    }
    if *lock(&self.heads) == heads {
      return Ok(());
    }
    let mut tree = Tree::new();
    for (catalog, _) in &heads {
      let Some(head) = node.catalogs().head(catalog)? else {
        continue;
      };
      if head.verify()?.0.header.kind != CatalogKind::Content {
        continue;
      }
      // An error leaves the tree as it is, and the next refresh tries again.
      let Some((verified, view)) = node.accepted(*catalog)? else {
        continue;
      };
      let records = view.iter().map(|(_, v)| v.entry.clone()).collect();
      tree.add_catalog(*catalog, &verified.header.name, records);
    }
    let listed: HashSet<String> = tree
      .files()
      .map(|file| file.record.content_id.to_string())
      .collect();
    self.cache.retain(&listed);
    *self.tree.write().unwrap_or_else(|p| p.into_inner()) = Arc::new(tree);
    *lock(&self.heads) = heads;
    Ok(())
  }

  /// Opens `file` for reading. Blocks on the network, so it is called from
  /// a blocking thread.
  fn open(&self, file: &MountedFile) -> Result<FileReader, NodeError> {
    let node = self.node.upgrade().ok_or_else(reader::gone)?;
    let cache = Arc::clone(&self.cache);
    FileReader::open(&node, &self.runtime, file.catalog, &file.record, cache)
  }
}
