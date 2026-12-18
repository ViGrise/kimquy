//! A running node: its key, network, catalogs and store, and the upkeep it
//! repeats while it runs.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use kimquy_catalog::{CatalogId, CatalogKind, DirectoryEntry, Record, RemovalReason};
use kimquy_content::ContentId;
use kimquy_net::Network;
use kimquy_net::bootstrap::{load_peers, save_peers};
use kimquy_search::SearchIndex;
use kimquy_store::Store;

use crate::{Catalogs, NodeConfig, NodeError, NodeProvider, publish_catalog, sync_catalog};

const KEY_FILE: &str = "node.key";
const POW_FILE: &str = "node.pow";
const PEERS_FILE: &str = "peers";
/// Search index folder under the store folder.
pub const SEARCH_FOLDER: &str = "search";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
  // A panic while holding the lock leaves plain data, which stays usable.
  mutex
    .lock()
    .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What one round of upkeep did.
#[derive(Debug, Default)]
pub struct Upkeep {
  /// Catalogs synced.
  pub synced: Vec<CatalogId>,
  /// Catalogs whose head and holder record were published.
  pub announced: Vec<CatalogId>,
  /// Catalogs whose search entries were rebuilt.
  pub indexed: Vec<CatalogId>,
  /// Catalogs that failed to sync or publish, with the reason. A failure
  /// leaves the other catalogs and later rounds unaffected.
  pub failed: Vec<(CatalogId, String)>,
}

/// A running node.
pub struct Node {
  folder: PathBuf,
  search: Arc<Mutex<SearchIndex>>,
  /// The head each catalog's search entries were built from.
  indexed: Mutex<HashMap<CatalogId, Vec<u8>>>,
  config: NodeConfig,
  network: Network,
  catalogs: Catalogs,
  store: Arc<Store>,
}

impl Node {
  /// Starts a node on the store folder `folder`: loads or creates its key,
  /// opens its catalogs and store, starts the network, and joins through
  /// its peer cache and the configured seeds.
  pub async fn start(folder: &Path, config: NodeConfig) -> Result<Self, NodeError> {
    fs::create_dir_all(folder)?;
    let secret_key = load_or_create_key(&folder.join(KEY_FILE))?;
    let mut net_config = config.net_config(secret_key)?;
    net_config.pow_nonce = Some(load_or_find_pow(&folder.join(POW_FILE), secret_key).await?);
    let catalogs = Catalogs::open(folder)?;
    let store = Arc::new(Store::open(folder).map_err(|e| NodeError::Unavailable(e.to_string()))?);
    let provider = Arc::new(NodeProvider::new(
      catalogs.clone(),
      Some(Arc::clone(&store)),
    ));
    let network = Network::bind(&net_config, provider).await?;
    let cached = load_peers(&folder.join(PEERS_FILE))?;
    network.join(&cached, &net_config.seed_records()?).await;
    let search = SearchIndex::open(&folder.join(SEARCH_FOLDER))
      .map_err(|e| NodeError::Unavailable(e.to_string()))?;
    Ok(Self {
      folder: folder.to_path_buf(),
      search: Arc::new(Mutex::new(search)),
      indexed: Mutex::new(HashMap::new()),
      config,
      network,
      catalogs,
      store,
    })
  }

  /// The node's network.
  pub fn network(&self) -> &Network {
    &self.network
  }

  /// The node's catalogs.
  pub fn catalogs(&self) -> &Catalogs {
    &self.catalogs
  }

  /// The node's store.
  pub fn store(&self) -> &Store {
    &self.store
  }

  /// Creates a catalog published from this node; see [`crate::create_catalog`].
  pub fn create_catalog(
    &self,
    name: &str,
    contact: &str,
    recovery_out: &Path,
  ) -> Result<CatalogId, NodeError> {
    crate::create_catalog(&self.folder, &self.catalogs, name, contact, recovery_out)
  }

  /// Publishes a file in a catalog this node publishes; see [`crate::publish_file`].
  pub fn publish_file(
    &self,
    catalog: CatalogId,
    file: &Path,
    info: crate::FileInfo,
  ) -> Result<ContentId, NodeError> {
    crate::publish_file(
      &self.folder,
      &self.store,
      &self.catalogs,
      catalog,
      file,
      info,
    )
  }

  /// Removes a file from a catalog this node publishes.
  pub fn unpublish_file(
    &self,
    catalog: CatalogId,
    content: ContentId,
    reason: RemovalReason,
    note: Option<String>,
  ) -> Result<(), NodeError> {
    crate::unpublish_file(&self.folder, &self.catalogs, catalog, content, reason, note)
  }

  /// The configuration the node runs with.
  pub fn config(&self) -> &NodeConfig {
    &self.config
  }

  /// One round of upkeep: refreshes the node's DHT neighborhood and address
  /// record, syncs every subscribed catalog, publishes the head and a holder
  /// record for each catalog with a quota, drops expired DHT records, and
  /// saves the peer cache.
  pub async fn upkeep(&self) -> Result<Upkeep, NodeError> {
    let mut report = Upkeep::default();
    self.network.join(&[], &[]).await;
    let _ = self.network.dht().publish_address().await;
    for catalog in self.config.subscriptions() {
      match sync_catalog(&self.network, &self.catalogs, catalog).await {
        Ok(_) => report.synced.push(catalog),
        Err(e) => report.failed.push((catalog, e.to_string())),
      }
    }
    let held = self
      .config
      .subscriptions()
      .into_iter()
      .chain(self.published()?);
    for catalog in held {
      let quota = self.config.quota(catalog)?;
      if quota > 0
        && self.catalogs.head(&catalog)?.is_some()
        && !report.announced.contains(&catalog)
      {
        match publish_catalog(&self.network, &self.catalogs, catalog, quota).await {
          Ok(()) => report.announced.push(catalog),
          Err(e) => report.failed.push((catalog, e.to_string())),
        }
      }
    }
    report.indexed = self.index().await?;
    self.network.dht().expire();
    save_peers(
      &self.folder.join(PEERS_FILE),
      &self.network.dht().snapshot(),
    )?;
    Ok(report)
  }

  /// Rebuilds the search entries of each subscribed or published catalog
  /// whose head changed, and drops the entries of every other catalog.
  async fn index(&self) -> Result<Vec<CatalogId>, NodeError> {
    let mut wanted = self.config.subscriptions();
    wanted.extend(self.published()?);
    let mut changed = Vec::new();
    for catalog in &wanted {
      if let Some(head) = self.catalogs.head(catalog)? {
        let bytes = head.encode()?;
        if lock(&self.indexed).get(catalog) != Some(&bytes) {
          changed.push((*catalog, bytes));
        }
      }
    }
    let dropped: Vec<CatalogId> = self
      .catalogs
      .known()?
      .into_iter()
      .filter(|c| !wanted.contains(c))
      .collect();
    let (catalogs, search) = (self.catalogs.clone(), Arc::clone(&self.search));
    let done =
      tokio::task::spawn_blocking(move || -> Result<Vec<(CatalogId, Vec<u8>)>, NodeError> {
        let mut index = lock(&search);
        let search_error = |e: kimquy_search::SearchError| NodeError::Unavailable(e.to_string());
        for catalog in dropped {
          index.remove_catalog(catalog).map_err(search_error)?;
        }
        let mut done = Vec::new();
        for (catalog, bytes) in changed {
          let kind = match catalogs.head(&catalog)? {
            Some(head) => head.verify()?.0.header.kind,
            None => continue,
          };
          // A catalog whose trees are not all here yet is indexed after a later sync.
          let built = match kind {
            CatalogKind::Content => match catalogs.view::<Record>(&catalog) {
              Ok(Some((_, view))) => index
                .update_catalog(catalog, &view)
                .map_err(search_error)
                .map(|()| true)?,
              _ => false,
            },
            CatalogKind::Directory => match catalogs.view::<DirectoryEntry>(&catalog) {
              Ok(Some((_, view))) => index
                .update_directory(catalog, &view)
                .map_err(search_error)
                .map(|()| true)?,
              _ => false,
            },
            CatalogKind::Blocklist => true,
          };
          if built {
            done.push((catalog, bytes));
          }
        }
        Ok(done)
      })
      .await
      .map_err(|e| NodeError::Unavailable(e.to_string()))??;
    let mut indexed = lock(&self.indexed);
    let mut rebuilt = Vec::new();
    for (catalog, bytes) in done {
      indexed.insert(catalog, bytes);
      rebuilt.push(catalog);
    }
    Ok(rebuilt)
  }

  /// Catalogs the node publishes: those whose heads it keeps without
  /// subscribing to them.
  fn published(&self) -> Result<Vec<CatalogId>, NodeError> {
    let subscribed = self.config.subscriptions();
    Ok(
      self
        .catalogs
        .known()?
        .into_iter()
        .filter(|c| !subscribed.contains(c))
        .collect(),
    )
  }

  /// Runs upkeep every `interval` until `stop` completes, then shuts down.
  /// Network failures are reported per catalog by [`Node::upkeep`]; only a
  /// failure of the node's own files stops it.
  pub async fn run_until(
    self,
    interval: Duration,
    stop: impl Future<Output = ()>,
  ) -> Result<(), NodeError> {
    let mut ticks = tokio::time::interval(interval);
    tokio::pin!(stop);
    loop {
      tokio::select! {
        _ = ticks.tick() => { self.upkeep().await?; }
        () = &mut stop => break,
      }
    }
    self.shutdown().await
  }

  /// Saves the peer cache and closes every connection.
  pub async fn shutdown(self) -> Result<(), NodeError> {
    save_peers(
      &self.folder.join(PEERS_FILE),
      &self.network.dht().snapshot(),
    )?;
    self.network.shutdown().await?;
    Ok(())
  }
}

/// Reads the node key, or creates one from the operating system's random
/// source. The file is readable by its owner only.
fn load_or_create_key(path: &Path) -> Result<[u8; 32], NodeError> {
  match fs::read(path) {
    Ok(bytes) => bytes
      .try_into()
      .map_err(|_| NodeError::Config(format!("{} is not a 32-byte key", path.display()))),
    Err(e) if e.kind() == io::ErrorKind::NotFound => {
      let key = iroh::SecretKey::generate().to_bytes();
      crate::publish::write_secret(path, &key)?;
      Ok(key)
    }
    Err(e) => Err(e.into()),
  }
}

/// Reads the proof-of-work nonce kept with the key, or finds and keeps one.
async fn load_or_find_pow(path: &Path, secret_key: [u8; 32]) -> Result<u64, NodeError> {
  let public_key = *iroh::SecretKey::from_bytes(&secret_key).public().as_bytes();
  if let Ok(text) = fs::read_to_string(path)
    && let Ok(nonce) = text.trim().parse::<u64>()
    && kimquy_net::dht::pow_valid(&public_key, nonce)
  {
    return Ok(nonce);
  }
  let nonce = tokio::task::spawn_blocking(move || kimquy_net::dht::find_pow(&public_key))
    .await
    .map_err(|e| NodeError::Unavailable(e.to_string()))?;
  fs::write(path, nonce.to_string())?;
  Ok(nonce)
}
