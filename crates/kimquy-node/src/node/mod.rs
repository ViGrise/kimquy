//! A running node: its key, network, catalogs and store, and the upkeep it
//! repeats while it runs.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use std::collections::HashMap;
use std::sync::Mutex;

use kimquy_bittorrent::{BitTorrentClient, BitTorrentSource};
use kimquy_catalog::{CatalogId, CatalogKind, DirectoryEntry, Record};
use kimquy_erasure::{LayoutId, LayoutRecord};
use kimquy_net::Network;
use kimquy_net::bootstrap::{load_peers, save_peers};
use kimquy_replicate::standing::Standing;
use kimquy_search::SearchIndex;
use kimquy_sources::{HttpSource, IrohBlobsSource, PluginSource, Source};
use kimquy_store::Store;
use kimquy_wire::Wire;
use tokio::sync::Notify;

mod locations;
mod needs;
mod pace;
mod read;
mod replicate;
mod seed;
mod status;

pub use needs::{ESTABLISHED_AFTER, Need};
pub use read::ReadReport;
pub use replicate::{Audits, Replication};
pub use status::{CatalogStatus, FileStatus, HolderStanding, HolderStatus, MAX_LISTED};

use crate::control::ControlServer;
use crate::locate::{IpData, Location};
use crate::{
  Blocklist, Catalogs, Commands, FolderReport, Importer, NodeConfig, NodeError, NodeProvider,
  PublishFolders, Publisher, lock, publish_catalog, sync_catalog,
};

const KEY_FILE: &str = "node.key";
const POW_FILE: &str = "node.pow";
const PEERS_FILE: &str = "peers";
/// State folder of the pluggable transport program.
const TRANSPORT_FOLDER: &str = "transport";
/// Pieces the BitTorrent source downloads, until their range is read.
const BITTORRENT_FOLDER: &str = "bittorrent";
/// Search index folder under the store folder.
pub const SEARCH_FOLDER: &str = "search";

/// What one round of upkeep did.
#[derive(Debug, Default)]
pub struct Upkeep {
  /// Catalogs synced.
  pub synced: Vec<CatalogId>,
  /// Catalogs whose head and holder record were published.
  pub announced: Vec<CatalogId>,
  /// Catalogs whose search entries were rebuilt.
  pub indexed: Vec<CatalogId>,
  /// What replication did for each catalog the node holds.
  pub replicated: Vec<(CatalogId, Replication)>,
  /// What the audits of each catalog's holders found.
  pub audits: Vec<(CatalogId, Audits)>,
  /// What the scan of each publish folder found or published.
  pub folders: Vec<FolderReport>,
  /// Torrents the node seeds after the round.
  pub seeding: usize,
  /// Catalogs that failed to sync or publish, with the reason. A failure
  /// leaves the other catalogs and later rounds unaffected.
  pub failed: Vec<(CatalogId, String)>,
  /// Catalogs this node publishes that have files below their durability
  /// target, checked once every [`ALERT_EVERY`] seconds per catalog.
  pub alerts: Vec<Alert>,
}

/// A catalog this node publishes with too few holders, or with files below
/// their durability target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
  /// The catalog.
  pub catalog: CatalogId,
  /// Holders in good standing, this node included.
  pub holders: u32,
  /// Holders the catalog needs: the most shards a group of any file has.
  pub needed: u32,
  /// Files with a group below its target.
  pub below_target: u64,
  /// Files with a group that only an external source can rebuild.
  pub needs_source: u64,
}

/// Seconds between two durability checks of a catalog the node publishes.
/// A check asks every holder about every file, so it runs rarely.
pub const ALERT_EVERY: u64 = 24 * 60 * 60;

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
  publisher: Publisher,
  /// The publish folders, scanned every upkeep round.
  folders: PublishFolders,
  /// Audit results of other holders, from this node's own audits.
  standing: Arc<Mutex<Standing>>,
  /// Layout records of files this node holds no shard of.
  layouts: Mutex<HashMap<LayoutId, Arc<LayoutRecord>>>,
  /// When each catalog's holders were last audited.
  audited: Mutex<HashMap<CatalogId, u64>>,
  /// External sources, used when holders cannot rebuild a group.
  sources: Vec<Arc<dyn Source>>,
  /// The BitTorrent client, which reads `btih` sources and seeds.
  bittorrent: Arc<BitTorrentClient>,
  /// Torrents of files the node holds shards of, fetched from their swarms.
  torrents: seed::SwarmTorrents,
  /// The pluggable transport relay connections go through, while it runs.
  _wire: Option<Wire>,
  /// Country and network data for IP addresses.
  ip_data: IpData,
  /// ContentIDs the node refuses to store or serve.
  blocklist: Arc<Blocklist>,
  /// When each catalog the node publishes was last checked for alerts.
  checked: Mutex<HashMap<CatalogId, u64>>,
  /// Sources and identifiers that returned bytes failing the layout
  /// record, with when they did; skipped for [`kimquy_replicate::standing::LOST_FOR`].
  bad_sources: Mutex<HashMap<(String, String), u64>>,
  /// When each external source may start its next group, to keep it to its
  /// `sources.<name>.rate`.
  source_pace: Mutex<HashMap<String, std::time::Instant>>,
  /// Where this node saw each holder, from the addresses it was reached at.
  seen: Mutex<HashMap<[u8; 32], Location>>,
  /// Locations of relays by URL, with when they were looked up.
  relays: Mutex<HashMap<String, (Location, u64)>>,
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
    let wire = match config.transport()? {
      Some(transport) => {
        let wire = Wire::start(
          &transport.name,
          &transport.command,
          &folder.join(TRANSPORT_FOLDER),
          transport.bridges,
        )
        .await
        .map_err(|e| NodeError::Unavailable(e.to_string()))?;
        net_config.proxy = Some(wire.proxy_url());
        Some(wire)
      }
      None => None,
    };
    let catalogs = Catalogs::open(folder)?;
    let store = Arc::new(Store::open(folder).map_err(|e| NodeError::Unavailable(e.to_string()))?);
    let blocklist = Arc::new(Blocklist::load(&config, &catalogs)?);
    let standing = Arc::new(Mutex::new(Standing::default()));
    let provider = Arc::new(
      NodeProvider::new(catalogs.clone(), Some(Arc::clone(&store)))
        .with_blocklist(Arc::clone(&blocklist))
        .with_standing(Arc::clone(&standing)),
    );
    let network = Network::bind(&net_config, provider).await?;
    let cached = load_peers(&folder.join(PEERS_FILE))?;
    network.join(&cached, &net_config.seed_records()?).await;
    let search = SearchIndex::open(&folder.join(SEARCH_FOLDER))
      .map_err(|e| NodeError::Unavailable(e.to_string()))?;
    let publisher = Publisher::new(folder, Arc::clone(&store), catalogs.clone());
    let bittorrent = Arc::new(BitTorrentClient::new(
      config.bittorrent(&folder.join(BITTORRENT_FOLDER))?,
      tokio::runtime::Handle::current(),
    ));
    Ok(Self {
      folders: PublishFolders::new(
        config.folders().to_vec(),
        folder,
        Arc::clone(&store),
        publisher.clone(),
      ),
      publisher,
      standing,
      layouts: Mutex::new(HashMap::new()),
      audited: Mutex::new(HashMap::new()),
      sources: start_sources(folder, &config, &network, &bittorrent).await?,
      bittorrent,
      torrents: seed::SwarmTorrents::new(folder),
      ip_data: config.ip_data()?,
      blocklist,
      bad_sources: Mutex::new(HashMap::new()),
      source_pace: Mutex::new(HashMap::new()),
      checked: Mutex::new(HashMap::new()),
      seen: Mutex::new(HashMap::new()),
      relays: Mutex::new(HashMap::new()),
      _wire: wire,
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

  /// Applies the requests commands send: publishing, importing and
  /// reporting on publish folders.
  pub fn commands(&self) -> Commands {
    Commands::new(
      self.publisher.clone(),
      Importer::new(
        &self.folder,
        Arc::clone(&self.store),
        self.catalogs.clone(),
        self.config.clone(),
      ),
      self.folders.clone(),
      self.catalogs.clone(),
      Arc::clone(&self.store),
    )
  }

  /// Applies changes to the catalogs this node publishes.
  pub fn publisher(&self) -> &Publisher {
    &self.publisher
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
    let folders = self.folders.clone();
    report.folders = tokio::task::spawn_blocking(move || folders.scan(true))
      .await
      .map_err(|e| NodeError::Unavailable(e.to_string()))??;
    self.network.join(&[], &[]).await;
    let _ = self.network.dht().publish_address().await;
    let mut followed = self.config.subscriptions();
    for feed in self.config.blocklist_feeds()? {
      if !followed.contains(&feed) {
        followed.push(feed);
      }
    }
    for catalog in followed {
      match sync_catalog(&self.network, &self.catalogs, catalog).await {
        Ok(_) => report.synced.push(catalog),
        Err(e) => report.failed.push((catalog, e.to_string())),
      }
    }
    self.blocklist.refresh(&self.config, &self.catalogs)?;
    let location = self.own_location().await;
    for catalog in self.held()? {
      let quota = self.config.quota(catalog)?;
      if quota > 0
        && self.catalogs.head(&catalog)?.is_some()
        && !report.announced.contains(&catalog)
      {
        match publish_catalog(&self.network, &self.catalogs, catalog, quota, &location).await {
          Ok(()) => report.announced.push(catalog),
          Err(e) => report.failed.push((catalog, e.to_string())),
        }
      }
    }
    for catalog in self.held()? {
      let quota = self.config.quota(catalog)?;
      match self.maintain(catalog, quota, true, false).await {
        Ok((replication, audits)) => {
          report.replicated.push((catalog, replication));
          report.audits.push((catalog, audits));
        }
        Err(e) => report.failed.push((catalog, e.to_string())),
      }
    }
    for catalog in self.published()? {
      let due = lock(&self.checked)
        .get(&catalog)
        .is_none_or(|at| now().saturating_sub(*at) >= ALERT_EVERY);
      if !due {
        continue;
      }
      lock(&self.checked).insert(catalog, now());
      match self.status(catalog).await {
        Ok(status) => {
          let holders = status
            .holders
            .iter()
            .filter(|h| h.standing != HolderStanding::Lost && h.capacity > 0)
            .count() as u32;
          if status.below_target > 0 || holders < status.shards_per_group {
            report.alerts.push(Alert {
              catalog,
              holders,
              needed: status.shards_per_group,
              below_target: status.below_target,
              needs_source: status.needs_source,
            });
          }
        }
        Err(e) => report.failed.push((catalog, e.to_string())),
      }
    }
    report.seeding = self.seed().await?;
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

  /// Audits every other holder of `catalog` once. Upkeep audits a sample
  /// that follows the catalog's daily budget.
  pub async fn audit_holders(&self, catalog: CatalogId) -> Result<Audits, NodeError> {
    let quota = self.config.quota(catalog)?;
    Ok(self.maintain(catalog, quota, false, true).await?.1)
  }

  /// Catalogs the node subscribes to or publishes.
  fn held(&self) -> Result<Vec<CatalogId>, NodeError> {
    let mut held = self.config.subscriptions();
    held.extend(self.published()?);
    Ok(held)
  }

  /// Catalogs the node publishes: those whose heads it keeps without
  /// subscribing to them or following them as blocklist feeds.
  fn published(&self) -> Result<Vec<CatalogId>, NodeError> {
    let mut followed = self.config.subscriptions();
    followed.extend(self.config.blocklist_feeds()?);
    Ok(
      self
        .catalogs
        .known()?
        .into_iter()
        .filter(|c| !followed.contains(c))
        .collect(),
    )
  }

  /// Runs upkeep every `interval`, and after each change that arrives over
  /// the control channel, until `stop` completes; then shuts down. Each
  /// round's report goes to `after_round`. Network
  /// failures are reported per catalog by [`Node::upkeep`]; only a failure
  /// of the node's own files stops it.
  pub async fn run_until(
    self,
    interval: Duration,
    stop: impl Future<Output = ()>,
    mut after_round: impl FnMut(&Upkeep),
  ) -> Result<(), NodeError> {
    let control = ControlServer::open(&self.folder).await?;
    let changed = Arc::new(Notify::new());
    let stopping = Arc::new(Notify::new());
    let node = Arc::new(self);
    let control = tokio::spawn(control.serve(
      Arc::clone(&node),
      Arc::clone(&changed),
      Arc::clone(&stopping),
    ));
    let mut ticks = tokio::time::interval(interval);
    tokio::pin!(stop);
    let ran = loop {
      tokio::select! {
        _ = ticks.tick() => {}
        () = changed.notified() => {}
        () = &mut stop => break Ok(()),
      }
      match node.upkeep().await {
        Ok(report) => after_round(&report),
        Err(e) => break Err(e),
      }
    };
    stopping.notify_one();
    let _ = control.await;
    ran?;
    let node = Arc::try_unwrap(node)
      .map_err(|_| NodeError::Unavailable("a control request still holds the node".into()))?;
    node.shutdown().await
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

/// The built-in sources, then the source plugins the configuration names,
/// each started and asked for its schemes. Plugins write ranges to `tmp`.
async fn start_sources(
  folder: &Path,
  config: &NodeConfig,
  network: &Network,
  bittorrent: &Arc<BitTorrentClient>,
) -> Result<Vec<Arc<dyn Source>>, NodeError> {
  let mut sources: Vec<Arc<dyn Source>> = vec![
    Arc::new(HttpSource::new()),
    Arc::new(IrohBlobsSource::new(
      network.endpoint().clone(),
      tokio::runtime::Handle::current(),
    )),
    Arc::new(BitTorrentSource::new(Arc::clone(bittorrent))),
  ];
  for plugin in config.plugins()? {
    let scratch = folder.join("tmp");
    let started = tokio::task::spawn_blocking(move || {
      PluginSource::start(
        &plugin.name,
        &plugin.command,
        plugin.exposes_address,
        &scratch,
      )
      .map_err(|e| NodeError::Config(format!("sources.{}.command: {e}", plugin.name)))
    })
    .await
    .map_err(|e| NodeError::Unavailable(e.to_string()))??;
    sources.push(Arc::new(started));
  }
  Ok(sources)
}

fn now() -> u64 {
  std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)
    .map_or(0, |d| d.as_secs())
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
