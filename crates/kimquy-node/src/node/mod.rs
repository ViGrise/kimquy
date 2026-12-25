//! A running node: its key, network, catalogs and store, and the upkeep it
//! repeats while it runs.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Mutex, RwLock};

use kimquy_bittorrent::BitTorrentClient;
use kimquy_catalog::{CatalogId, MergedView, Record, VerifiedCatalog};
use kimquy_content::ContentId;
use kimquy_erasure::LayoutId;
use kimquy_net::bootstrap::{load_peers, save_peers};
use kimquy_net::dht::NodeId;
use kimquy_net::{AddressMode, Network};
use kimquy_replicate::standing::Standing;
use kimquy_search::SearchIndex;
use kimquy_sources::HttpSource;
use kimquy_store::{LayoutCache, Owner, Store, StoreError};
use kimquy_wire::{ConnectProxy, Wire};
use tokio::sync::Notify;
use tokio::time::MissedTickBehavior;

mod file_transfers;
mod index;
mod ip_download;
mod leftovers;
mod locations;
mod names;
mod needs;
mod network_map;
mod outbox;
mod overview;
mod pace;
mod ratings;
mod read;
mod reads;
mod releases;
mod replicate;
mod seed;
mod seeds;
mod sources;
mod status;
mod survey;

pub(crate) use file_transfers::TransferBook;
pub use file_transfers::{FileTransfer, Flow, PeerId, TransferDetails, TransferPeer};
pub use names::NodeNames;
pub(crate) use names::SharedProfile;
pub use needs::{ESTABLISHED_AFTER, Need};
pub use network_map::{MapNode, MapRelay, NetworkMap};
pub use overview::{Activity, CatalogOverview, Event, Overview};
pub(crate) use ratings::SharedRatings;
pub(crate) use read::FoundFile;
pub use read::ReadReport;
pub use replicate::{Audits, Replication};
pub use seeds::{SeedNode, SeedStatus};
pub use status::{
  CatalogStatus, FileStatus, Files, HolderStanding, HolderStatus, MAX_LISTED, Spread,
};

use crate::config::IpDataFiles;
use crate::control::ControlServer;
use crate::folder::FolderWatch;
use crate::locate::IpData;
use crate::mount::Mounts;
use crate::updates::Updates;
use crate::{
  Blocklist, Catalogs, Commands, FolderReport, Guests, Importer, NodeConfig, NodeError,
  NodeProvider, PublishFolders, Publisher, lock, publish_catalog, sync_catalog,
};

/// File under the store folder with the key of the node.
pub const NODE_KEY_FILE: &str = "node.key";
const POW_FILE: &str = "node.pow";
const PEERS_FILE: &str = "peers";
/// State folder of the pluggable transport program.
const TRANSPORT_FOLDER: &str = "transport";
/// How long a starting node waits for its home relay.
const RELAY_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a stopping node waits for reads of its mounts.
const RELEASE_TIMEOUT: Duration = Duration::from_secs(30);
/// How often a node that starts again looks whether the store is free.
const STORE_RETRY: Duration = Duration::from_millis(500);
/// Target of events that programs keep out of log files.
const TERMINAL_ONLY: &str = "kimquy::terminal";
/// How often the logs tell of recovery keys that nobody checked.
const REMIND_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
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
  /// Locked catalogs with more or fewer files waiting for approval than
  /// after the round before, and how many wait.
  pub waiting: Vec<(CatalogId, u64)>,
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
  indexed: Mutex<HashMap<CatalogId, index::Indexed>>,
  /// Replaced whole by [`Node::reload`], so each use sees one file.
  config: RwLock<Arc<NodeConfig>>,
  /// The configuration the node started with, whose options in
  /// [`Applies::Restart`](crate::Applies::Restart) it keeps until it
  /// restarts.
  started: Arc<NodeConfig>,
  /// Wakes the upkeep loop for a round before the next tick.
  changed: Arc<Notify>,
  /// Tells the program that runs the node that a command asked for a
  /// restart.
  pub(crate) restart: Arc<Notify>,
  /// The watch on the publish folders while the node runs.
  watch: Mutex<Option<FolderWatch>>,
  network: Network,
  catalogs: Catalogs,
  store: Arc<Store>,
  /// What the node shares of the files it read.
  reads: reads::SharedReads,
  /// What the node moves at the moment.
  transfers: Arc<TransferBook>,
  /// What other nodes call themselves.
  names: names::NameBook,
  /// What this node calls itself, for peers that ask.
  profile: SharedProfile,
  /// Where the files of recent transfers are listed.
  listed: Mutex<HashMap<ContentId, (CatalogId, String, u64)>>,
  /// What happened since the node started.
  activity: overview::ActivityLog,
  /// When the logs last told of recovery keys that nobody checked.
  reminded: Mutex<Option<std::time::Instant>>,
  publisher: Publisher,
  /// The publish folders, scanned every upkeep round.
  folders: PublishFolders,
  /// Audit results of other holders, from this node's own audits.
  standing: Arc<Mutex<Standing>>,
  /// What this node says of them, for peers that ask.
  shared_ratings: SharedRatings,
  /// The holders of each catalog this node gives space to, which are the
  /// ones its ratings may name.
  rated: Mutex<HashMap<CatalogId, Vec<[u8; 32]>>>,
  /// What the nodes its operator trusts say.
  trusted: ratings::TrustedRatings,
  /// Layout records of files this node holds no shard of.
  layouts: Mutex<LayoutCache<LayoutId>>,
  /// The shards placement assigns to this node, by catalog.
  assigned: Mutex<HashMap<CatalogId, replicate::Assigned>>,
  /// When each catalog's holders were last audited.
  audited: Mutex<HashMap<CatalogId, u64>>,
  /// External sources, used when holders cannot rebuild a group, with the
  /// BitTorrent client. Replaced whole by [`Node::reload`].
  sources: RwLock<Arc<sources::Sources>>,
  /// Torrents of files the node holds shards of, fetched from their swarms.
  torrents: seed::SwarmTorrents,
  /// The pluggable transport relay connections go through, while it runs.
  wire: Option<Wire>,
  /// What keeps a relay-only node without a transport from connecting to
  /// relays its operator did not name.
  relay_proxy: Option<ConnectProxy>,
  /// Country and network data for IP addresses, with the files it came
  /// from.
  ip_data: RwLock<Arc<(IpDataFiles, IpData)>>,
  /// The download of IP data the node keeps itself.
  ip_download: ip_download::IpDownloads,
  /// Whether a newer release is out.
  releases: releases::Releases,
  /// Messages on their way to `alerts.webhook`.
  outbox: Arc<outbox::Outbox>,
  /// The catalogs this node publishes that were short of holders when they
  /// were last checked.
  weak: Mutex<BTreeMap<CatalogId, Alert>>,
  /// What the operator approved of locked catalogs.
  updates: Updates,
  /// How many files of each catalog waited for approval in the last round.
  waited: Mutex<HashMap<CatalogId, u64>>,
  /// ContentIDs the node refuses to store or serve.
  blocklist: Arc<Blocklist>,
  /// Held while the blocklist is read again.
  refreshing: Mutex<()>,
  /// What the node found out about the files of the catalogs whose status
  /// was asked.
  surveys: Mutex<HashMap<CatalogId, status::SharedSurvey>>,
  /// When each catalog the node publishes was last checked for alerts.
  checked: Mutex<HashMap<CatalogId, u64>>,
  /// Sources and identifiers that returned bytes failing the layout
  /// record, with when they did; skipped for [`kimquy_replicate::standing::LOST_FOR`].
  bad_sources: Mutex<HashMap<(String, String), u64>>,
  /// When each external source may start its next group, to keep it to its
  /// `sources.<name>.rate`.
  source_pace: Mutex<HashMap<String, std::time::Instant>>,
  /// Where this node saw each holder, from the addresses it was reached at.
  seen: Mutex<HashMap<[u8; 32], locations::Seen>>,
  /// Files released while a round runs, which it takes from an older view of
  /// their catalogs and must not fetch again.
  removed: Mutex<HashSet<(CatalogId, ContentId)>>,
  /// Locations of relays by URL, with when they were looked up.
  relays: Mutex<HashMap<String, locations::RelaySeen>>,
  /// What answers guests while the node runs, when it has a page for them.
  guests: Option<Arc<Guests>>,
}

impl Node {
  /// Starts a node on the store folder `folder`: loads or creates its key,
  /// opens its catalogs and store, starts the network, and joins through
  /// its peer cache and the configured seeds.
  pub async fn start(folder: &Path, config: NodeConfig) -> Result<Self, NodeError> {
    fs::create_dir_all(folder)?;
    tracing::info!(
      "Kimquy {}, store folder {}",
      crate::VERSION,
      folder.display()
    );
    config.log_settings()?;
    let secret_key = load_or_create_key(&folder.join(NODE_KEY_FILE))?;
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
    let relay_proxy = if wire.is_none() && net_config.address == AddressMode::RelayOnly {
      let proxy = ConnectProxy::direct(&net_config.relays)
        .await
        .map_err(|e| NodeError::Unavailable(e.to_string()))?;
      net_config.proxy = Some(proxy.url());
      Some(proxy)
    } else {
      None
    };
    let catalogs = Catalogs::open(folder)?;
    let store = Arc::new(Store::open(folder).map_err(|e| match e {
      StoreError::InUse => NodeError::StoreInUse,
      e => NodeError::Unavailable(e.to_string()),
    })?);
    leftovers::clean(folder);
    let reads = reads::SharedReads::open(folder, config.shared_reads()?)?;
    let blocklist = Arc::new(Blocklist::load(&config, &catalogs)?);
    let shared_ratings = SharedRatings::default();
    let standing = Arc::new(Mutex::new(ratings::load_standing(folder)));
    let transfers = Arc::new(TransferBook::default());
    let profile: SharedProfile = Arc::new(Mutex::new(names::profile_of(&config)?));
    let provider = Arc::new(
      NodeProvider::new(catalogs.clone(), Some(Arc::clone(&store)))
        .with_reads(Some(Arc::clone(reads.store())))
        .with_blocklist(Arc::clone(&blocklist))
        .with_standing(Arc::clone(&standing))
        .with_ratings(Arc::clone(&shared_ratings))
        .with_transfers(Arc::clone(&transfers))
        .with_profile(Arc::clone(&profile)),
    );
    let network = Network::bind(&net_config, provider).await?;
    if !net_config.relays.is_empty() {
      // The address record that peers and invites carry names the home relay,
      // the only way to reach a relay-only node, and for it to reach others.
      let _ = tokio::time::timeout(RELAY_TIMEOUT, network.online()).await;
    }
    let cached = load_peers(&folder.join(PEERS_FILE))?;
    let seeds = net_config.seed_records().await?;
    let answered = network.join(&cached, &seeds).await;
    tracing::info!(
      cached = cached.len(),
      seeds = seeds.len(),
      answered,
      contacts = network.dht().contacts(),
      "Joined the network"
    );
    let mut search = SearchIndex::open(&folder.join(SEARCH_FOLDER))
      .map_err(|e| NodeError::Unavailable(e.to_string()))?;
    if let Some(reader) = config.pdf_reader(folder.join("tmp")) {
      search.read_pdfs_with(reader);
    }
    let publisher = Publisher::new(
      folder,
      Arc::clone(&store),
      catalogs.clone(),
      Arc::clone(&blocklist),
    );
    publisher.set_threads(config.compute_threads()?);
    let sources = sources::Sources::start(
      folder,
      sources::SourceOptions::of(&config, folder)?,
      &network,
    )
    .await?;
    Ok(Self {
      folders: PublishFolders::new(
        config.folders().to_vec(),
        folder,
        Arc::clone(&store),
        publisher.clone(),
      ),
      publisher,
      standing,
      shared_ratings,
      rated: Mutex::default(),
      trusted: ratings::TrustedRatings::load(folder, &config.trusted_nodes()?),
      layouts: Mutex::default(),
      assigned: Mutex::default(),
      audited: Mutex::new(HashMap::new()),
      sources: RwLock::new(Arc::new(sources)),
      torrents: seed::SwarmTorrents::new(folder),
      ip_data: RwLock::new(Arc::new(ip_download::open(folder, &config)?)),
      ip_download: ip_download::IpDownloads::default(),
      releases: releases::Releases::default(),
      outbox: Arc::default(),
      weak: Mutex::default(),
      updates: Updates::new(folder, catalogs.clone()),
      waited: Mutex::default(),
      blocklist,
      refreshing: Mutex::new(()),
      bad_sources: Mutex::new(HashMap::new()),
      source_pace: Mutex::new(HashMap::new()),
      surveys: Mutex::default(),
      checked: Mutex::new(HashMap::new()),
      seen: Mutex::new(HashMap::new()),
      removed: Mutex::default(),
      relays: Mutex::new(HashMap::new()),
      guests: None,
      wire,
      relay_proxy,
      folder: folder.to_path_buf(),
      search: Arc::new(Mutex::new(search)),
      indexed: Mutex::new(HashMap::new()),
      started: Arc::new(config.clone()),
      config: RwLock::new(Arc::new(config)),
      changed: Arc::new(Notify::new()),
      restart: Arc::new(Notify::new()),
      watch: Mutex::new(None),
      network,
      catalogs,
      store,
      reads,
      transfers,
      names: Mutex::default(),
      profile,
      listed: Mutex::default(),
      activity: overview::ActivityLog::default(),
      reminded: Mutex::default(),
    })
  }

  /// Starts a node again on the store folder that one in this program just
  /// left. Work that could not be broken off, such as compressing a large
  /// file, may hold the store for a while, so this waits for it.
  pub async fn start_again(folder: &Path, config: NodeConfig) -> Result<Self, NodeError> {
    loop {
      match Self::start(folder, config.clone()).await {
        Err(NodeError::StoreInUse) => tokio::time::sleep(STORE_RETRY).await,
        started => return started,
      }
    }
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
        NodeConfig::clone(&self.config()),
      ),
      self.folders.clone(),
      self.catalogs.clone(),
      Arc::clone(&self.store),
      NodeConfig::clone(&self.config()),
    )
  }

  /// What tells whether [`Node::accepted`] changed with the same head of
  /// `catalog`.
  pub(crate) fn approval(&self, catalog: CatalogId) -> Vec<u8> {
    self.updates.state(&self.config(), catalog)
  }

  /// Applies changes to the catalogs this node publishes.
  pub fn publisher(&self) -> &Publisher {
    &self.publisher
  }

  /// The node's store folder.
  pub(crate) fn folder(&self) -> &Path {
    &self.folder
  }

  /// The configuration the node runs with.
  pub fn config(&self) -> Arc<NodeConfig> {
    Arc::clone(&self.config.read().unwrap_or_else(|p| p.into_inner()))
  }

  /// What answers guests once [`Node::run_until`] runs the node.
  pub fn guests(&mut self) -> Arc<Guests> {
    Arc::clone(self.guests.get_or_insert_default())
  }

  /// Whether the node refuses `content`.
  pub(crate) fn blocks(&self, content: &ContentId) -> bool {
    self.blocklist.contains(content)
  }

  /// Differs once the blocklist changed.
  pub(crate) fn blocklist_revision(&self) -> u64 {
    self.blocklist.revision()
  }

  /// Notified when a command asks for a restart. The program that runs
  /// the node waits on it beside its own reasons to stop, then starts the
  /// node again.
  pub fn restart_requests(&self) -> Arc<Notify> {
    Arc::clone(&self.restart)
  }

  /// The external sources and the BitTorrent client the node runs with.
  fn sources(&self) -> Arc<sources::Sources> {
    Arc::clone(&self.sources.read().unwrap_or_else(|p| p.into_inner()))
  }

  /// The BitTorrent client, which reads `btih` sources and seeds.
  fn bittorrent(&self) -> Arc<BitTorrentClient> {
    Arc::clone(&self.sources().bittorrent)
  }

  /// Country and network data for IP addresses.
  fn ip_data(&self) -> Arc<(IpDataFiles, IpData)> {
    Arc::clone(&self.ip_data.read().unwrap_or_else(|p| p.into_inner()))
  }

  /// Runs with `config` from now on and has an upkeep round run soon.
  /// Options in [`Applies::Live`](crate::Applies::Live), subscriptions,
  /// the blocklist and the publish folders take effect at once: sources
  /// and the BitTorrent client restart when their options change, and new
  /// seeds are joined. Returns the options in
  /// [`Applies::Restart`](crate::Applies::Restart) whose value differs
  /// from the one the node started with, which it keeps until it restarts:
  /// a value set back waits for nothing. A configuration
  /// the node cannot run with changes nothing.
  pub async fn reload(&self, config: NodeConfig) -> Result<Vec<String>, NodeError> {
    let current = self.config();
    let config = current.carry_pdf_reader(config);
    let restart = self.started.restart_changes(&config)?;
    let serve = config.net_config([0; 32])?.serve;
    let shared_limit = config.shared_reads()?;
    let trusted = config.trusted_nodes()?;
    let threads = config.compute_threads()?;
    let profile = names::profile_of(&config)?;
    let ip_data = if ip_download::ip_files(&self.folder, &config)? != self.ip_data().0 {
      Some(ip_download::open(&self.folder, &config)?)
    } else {
      None
    };
    let source_options = sources::SourceOptions::of(&config, &self.folder)?;
    let sources = if source_options != self.sources().options {
      Some(sources::Sources::start(&self.folder, source_options, &self.network).await?)
    } else {
      None
    };
    let seeds = if config.seed_invites()? != current.seed_invites()? {
      config.net_config([0; 32])?.seed_records().await?
    } else {
      Vec::new()
    };

    self.blocklist.refresh(&config, &self.catalogs)?;
    if config.folders() != current.folders() {
      self.folders.replace(config.folders().to_vec());
      let mut watch = lock(&self.watch);
      if watch.is_some() || !config.folders().is_empty() {
        *watch = FolderWatch::start(config.folders(), &self.folder, Arc::clone(&self.changed));
      }
    }
    self.network.set_serve(serve);
    *lock(&self.profile) = profile;
    self.reads.set_limit(shared_limit)?;
    if !config.shares_ratings()? {
      *lock(&self.shared_ratings) = None;
    }
    self.trusted.trust(&trusted);
    self.publisher.set_threads(threads);
    if let Some(ip_data) = ip_data {
      *self.ip_data.write().unwrap_or_else(|p| p.into_inner()) = Arc::new(ip_data);
    }
    if let Some(sources) = sources {
      let old = std::mem::replace(
        &mut *self.sources.write().unwrap_or_else(|p| p.into_inner()),
        Arc::new(sources),
      );
      // Its session holds the address peers reach the client on, which the
      // new client may bind again.
      old.bittorrent.stop().await;
    }
    *self.config.write().unwrap_or_else(|p| p.into_inner()) = Arc::new(config);
    self.refresh_blocklist()?;
    if !seeds.is_empty() {
      let cached = load_peers(&self.folder.join(PEERS_FILE))?;
      self.network.join(&cached, &seeds).await;
    }
    self.changed.notify_one();
    self.touch();
    let after_restart = restart.join(", ");
    tracing::info!(after_restart, "The configuration was read again");
    Ok(restart)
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
    let me = NodeId::of(&self.network.public_key());
    if self.network.dht().find_node(me).await.is_empty() {
      // Nobody this node knows answers: it started before its seeds, or the
      // network was away.
      let cached = load_peers(&self.folder.join(PEERS_FILE))?;
      let seeds = self.config().net_config([0; 32])?.seed_records().await?;
      self.network.join(&cached, &seeds).await;
    }
    let mut followed = self.config().subscriptions();
    for feed in self.config().blocklist_feeds()? {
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
    // Other signers publish in catalogs of this node, too.
    for catalog in self.published()? {
      if self.has_other_signers(catalog)?
        && let Err(e) = sync_catalog(&self.network, &self.catalogs, catalog).await
      {
        report.failed.push((catalog, e.to_string()));
      }
    }
    self.refresh_blocklist()?;
    self.release_unfollowed()?;
    lock(&self.removed).clear();
    for catalog in self.held()? {
      if let Err(e) = self.await_approval(catalog, &mut report) {
        report.failed.push((catalog, e.to_string()));
      }
    }
    if let Err(e) = self.refresh_ip_data() {
      // Without IP data the node places nobody, and it tries again later.
      self.activity.add(None, Event::Trouble(e.to_string()));
    }
    self.look_for_release()?;
    let (announced, failed) = self.announce().await?;
    report.announced = announced;
    report.failed.extend(failed);
    for catalog in self.held()? {
      let quota = self.config().quota(catalog)?;
      match self.maintain(catalog, quota, true, false).await {
        Ok((replication, audits)) => {
          report.replicated.push((catalog, replication));
          report.audits.push((catalog, audits));
        }
        Err(e) => report.failed.push((catalog, e.to_string())),
      }
    }
    // Also those that the configuration follows, to give them space or to show
    // them to guests.
    let mut own = self.held()?;
    own.retain(|catalog| self.publisher.signs(*catalog));
    for catalog in own {
      let due = lock(&self.checked)
        .get(&catalog)
        .is_none_or(|at| now().saturating_sub(*at) >= ALERT_EVERY);
      if !due || !self.lists_files(catalog)? {
        continue;
      }
      // What was found long ago says little about today's holders.
      self.forget_old_surveys(catalog).await;
      match self.status(catalog).await {
        // A large catalog is judged once all of it was checked, in a later
        // round.
        Ok(status) if status.checked() < status.files => {}
        Ok(status) => {
          lock(&self.checked).insert(catalog, now());
          let holders = status
            .holders
            .iter()
            .filter(|h| h.standing != HolderStanding::Lost && h.capacity > 0)
            .count() as u32;
          if status.below_target > 0 || holders < status.shards_per_group {
            let alert = Alert {
              catalog,
              holders,
              needed: status.shards_per_group,
              below_target: status.below_target,
              needs_source: status.needs_source(),
            };
            let known = lock(&self.weak).insert(catalog, alert.clone());
            if known.is_none() {
              self.outbox.weak_catalog(&alert, &self.name_of(catalog));
            }
            report.alerts.push(alert);
          } else if lock(&self.weak).remove(&catalog).is_some() {
            self
              .outbox
              .recovered_catalog(catalog, &self.name_of(catalog));
          }
        }
        Err(e) => {
          lock(&self.checked).insert(catalog, now());
          report.failed.push((catalog, e.to_string()));
        }
      }
    }
    self.send_messages()?;
    self.exchange_ratings().await?;
    self.share_reads().await?;
    report.seeding = self.seed().await?;
    report.indexed = self.index().await?;
    self.compact_store().await;
    self.network.dht().expire();
    save_peers(
      &self.folder.join(PEERS_FILE),
      &self.network.dht().snapshot(),
    )?;
    self.activity.round(&report);
    self.remind_of_recovery_keys().await;
    Ok(report)
  }

  /// The name of a catalog, or its ID while the node does not know it.
  fn name_of(&self, catalog: CatalogId) -> String {
    let head = self.catalogs.head(&catalog).ok().flatten();
    let header = head.and_then(|head| Some(head.verify().ok()?.0.header.name));
    header.unwrap_or_else(|| catalog.to_string())
  }

  /// What calls servers for the node itself, which a node that hides its
  /// address does only through `sources.http.proxy`; `None` when it has none.
  /// `local` says whether it calls servers on this machine and its networks.
  fn outside_http(&self, local: bool) -> Result<Option<HttpSource>, NodeError> {
    let hides_address = self.relay_proxy.is_some() || self.wire.is_some();
    Ok(match self.config().http_proxy()? {
      Some(proxy) => Some(
        HttpSource::through(&proxy)
          .map_err(|e| NodeError::Config(format!("sources.http.proxy: {e}")))?,
      ),
      None if hides_address => None,
      None if local => Some(HttpSource::with_local_addresses()),
      None => Some(HttpSource::new()),
    })
  }

  /// Shows the invite on the terminal, once peers can call the node.
  fn log_invite(&self) -> bool {
    let invite = self.network.invite();
    if let Ok(invite) = &invite {
      tracing::info!(target: TERMINAL_ONLY, %invite, "Other nodes join through this one");
    }
    invite.is_ok()
  }

  /// Tells once a day which catalogs of this node have a recovery key that
  /// nobody showed it a copy of.
  async fn remind_of_recovery_keys(&self) {
    if lock(&self.reminded).is_some_and(|last| last.elapsed() < REMIND_EVERY) {
      return;
    }
    *lock(&self.reminded) = Some(std::time::Instant::now());
    let store = self.folder.clone();
    let listed = tokio::task::spawn_blocking(move || crate::CatalogKeys::list(&store)).await;
    let keys = match listed {
      Ok(Ok(keys)) => keys,
      Ok(Err(error)) => {
        tracing::warn!(%error, "The catalog keys cannot be read");
        return;
      }
      Err(_) => return,
    };
    for one in keys {
      let Some(recovery) = one.recovery.filter(|key| key.checked.is_none()) else {
        continue;
      };
      let (catalog, name) = (one.catalog, one.name);
      let written = recovery.written.filter(|_| recovery.present);
      let written = written.map(|file| file.display().to_string());
      tracing::warn!(
        %catalog,
        name,
        written,
        "Back up the recovery key of this catalog: without it nobody can replace a lost or stolen owner key. Keep it away from this machine, then check your copy: kimquy catalog check-recovery-key {catalog} --recovery-key <file>"
      );
    }
  }

  /// Gives the space of deleted short shards back.
  async fn compact_store(&self) {
    let stores = [Arc::clone(&self.store), Arc::clone(self.reads.store())];
    let compact = move || {
      stores
        .iter()
        .try_for_each(|s| s.compact_packs().map(|_| ()))
    };
    // What cannot be compacted now waits for the next round.
    if let Ok(Err(e)) = tokio::task::spawn_blocking(compact).await {
      self.activity.add(None, Event::Trouble(e.to_string()));
    }
  }

  /// Locks a catalog at the version the node has when nothing of it was
  /// approved yet, and reports how many of its files wait.
  fn await_approval(&self, catalog: CatalogId, report: &mut Upkeep) -> Result<(), NodeError> {
    let config = self.config();
    self.updates.begin(&config, catalog)?;
    let waiting = self.updates.waiting(&config, catalog)?.total;
    if lock(&self.waited).insert(catalog, waiting).unwrap_or(0) != waiting {
      report.waiting.push((catalog, waiting));
    }
    Ok(())
  }

  /// The files of `catalog` this node may hold and read: those it lists,
  /// without the ones that wait for approval.
  pub(crate) fn accepted(
    &self,
    catalog: CatalogId,
  ) -> Result<Option<(VerifiedCatalog, MergedView<Record>)>, NodeError> {
    self.updates.view(&self.config(), catalog)
  }

  /// Publishes the node's address record, and the head and a holder record of
  /// each catalog it gives space to. Returns the catalogs published and
  /// those that failed, with the reason.
  async fn announce(&self) -> Result<(Vec<CatalogId>, Vec<(CatalogId, String)>), NodeError> {
    let _ = self.network.dht().publish_address().await;
    let location = self.own_location().await;
    let (mut announced, mut failed) = (Vec::new(), Vec::new());
    for catalog in self.held()? {
      let space = self.space(catalog)?;
      if space > 0 && self.catalogs.head(&catalog)?.is_some() && !announced.contains(&catalog) {
        match publish_catalog(&self.network, &self.catalogs, catalog, space, &location).await {
          Ok(()) => announced.push(catalog),
          Err(e) => failed.push((catalog, e.to_string())),
        }
      }
    }
    Ok((announced, failed))
  }

  /// Announces the node every `interval` while a round of upkeep runs. The
  /// first replication of a large catalog takes longer than the records of
  /// its holders last.
  async fn keep_announced(self: Arc<Self>, interval: Duration) {
    loop {
      tokio::time::sleep(interval).await;
      // A failure shows in the next round's report, which does all of this,
      // too.
      let _ = self.honor_removals().await;
      let _ = self.announce().await;
      let _ = self.announce_reads().await;
    }
  }

  /// Syncs the catalogs and blocklist feeds the node follows, and releases
  /// the files that were removed or blocked since. A round may last for days,
  /// and a removal does not wait for its end.
  async fn honor_removals(&self) -> Result<(), NodeError> {
    let mut followed = self.config().subscriptions();
    followed.extend(self.config().blocklist_feeds()?);
    for catalog in followed {
      let _ = sync_catalog(&self.network, &self.catalogs, catalog).await;
    }
    self.refresh_blocklist()?;
    for catalog in self.held()? {
      let (publisher, store) = (self.publisher.clone(), Arc::clone(&self.store));
      let blocklist = Arc::clone(&self.blocklist);
      let release = move || {
        let owner = Owner(catalog.0);
        let store_error = |e: kimquy_store::StoreError| NodeError::Unavailable(e.to_string());
        let before = store.owned_by(owner).map_err(store_error)?;
        for content in before.iter().filter(|content| blocklist.contains(content)) {
          store.release(owner, *content).map_err(store_error)?;
        }
        publisher.release_unlisted(catalog)?;
        let after: HashSet<ContentId> = store
          .owned_by(owner)
          .map_err(store_error)?
          .into_iter()
          .collect();
        let gone = before
          .into_iter()
          .filter(|content| !after.contains(content));
        Ok::<_, NodeError>(gone.collect::<Vec<_>>())
      };
      let gone = tokio::task::spawn_blocking(release)
        .await
        .map_err(|e| NodeError::Unavailable(e.to_string()))??;
      let gone = gone.into_iter().map(|content| (catalog, content));
      lock(&self.removed).extend(gone);
    }
    Ok(())
  }

  /// Audits every other holder of `catalog` once. Upkeep audits a sample
  /// that follows the catalog's daily budget.
  pub async fn audit_holders(&self, catalog: CatalogId) -> Result<Audits, NodeError> {
    let quota = self.config().quota(catalog)?;
    Ok(self.maintain(catalog, quota, false, true).await?.1)
  }

  /// Catalogs the node subscribes to or publishes.
  pub(crate) fn held(&self) -> Result<Vec<CatalogId>, NodeError> {
    let mut held = self.config().subscriptions();
    held.extend(self.published()?);
    Ok(held)
  }

  /// The capacity the node announces for `catalog`: its quota. A publisher
  /// keeps its own files whole without one, and is at first the only node
  /// others can find the catalog and its files on, so it announces 1 byte:
  /// a holder whose copies count, and to which placement sends next to
  /// nothing.
  pub(crate) fn space(&self, catalog: CatalogId) -> Result<u64, NodeError> {
    let quota = self.config().quota(catalog)?;
    Ok(if self.publisher.signs(catalog) {
      quota.max(1)
    } else {
      quota
    })
  }

  /// Reads the blocklist again. One caller at a time takes the configuration
  /// and writes what it says, so the blocklist ends as the latest
  /// configuration has it.
  fn refresh_blocklist(&self) -> Result<(), NodeError> {
    let _refreshing = lock(&self.refreshing);
    self.blocklist.refresh(&self.config(), &self.catalogs)?;
    Ok(())
  }

  /// Whether a node other than this one may publish in `catalog`, which this
  /// node publishes.
  fn has_other_signers(&self, catalog: CatalogId) -> Result<bool, NodeError> {
    let Some(head) = self.catalogs.head(&catalog)? else {
      return Ok(false);
    };
    Ok(self.publisher.signs(catalog) && head.verify()?.0.header.signers.len() > 1)
  }

  /// Whether `catalog` lists files.
  fn lists_files(&self, catalog: CatalogId) -> Result<bool, NodeError> {
    let Some(head) = self.catalogs.head(&catalog)? else {
      return Ok(false);
    };
    Ok(head.verify()?.0.header.kind == kimquy_catalog::CatalogKind::Content)
  }

  /// Catalogs the node publishes: those it holds a signing key of, without
  /// subscribing to them or following them as blocklist feeds.
  fn published(&self) -> Result<Vec<CatalogId>, NodeError> {
    let mut followed = self.config().subscriptions();
    followed.extend(self.config().blocklist_feeds()?);
    Ok(
      self
        .catalogs
        .known()?
        .into_iter()
        .filter(|c| !followed.contains(c) && self.publisher.signs(*c))
        .collect(),
    )
  }

  /// Releases the shards kept for catalogs the node no longer follows, since
  /// a node holds only what its operator chose. Files kept whole stay for the
  /// operator to decide on: they may be the only copy.
  fn release_unfollowed(&self) -> Result<(), NodeError> {
    let store_error = |e: kimquy_store::StoreError| NodeError::Unavailable(e.to_string());
    let held = self.held()?;
    for catalog in self.catalogs.known()? {
      if held.contains(&catalog) {
        continue;
      }
      let owner = Owner(catalog.0);
      for content in self.store.owned_by(owner).map_err(store_error)? {
        let whole = self.store.whole_file_path(content).map_err(store_error)?;
        if whole.is_none() {
          self.store.release(owner, content).map_err(store_error)?;
        }
      }
    }
    Ok(())
  }

  /// Runs upkeep every `interval`, after each change that arrives over the
  /// control channel, and once a relay that did not answer at the start does,
  /// until `stop` completes, which breaks off a round under way; then shuts
  /// down. A round that takes longer than `interval` leaves the node
  /// announced. Each round's report goes to `after_round`. Network failures
  /// are reported per catalog by [`Node::upkeep`]; only a failure of the
  /// node's own files stops it.
  pub async fn run_until(
    self,
    interval: Duration,
    stop: impl Future<Output = ()>,
    mut after_round: impl FnMut(&Upkeep),
  ) -> Result<(), NodeError> {
    let control = ControlServer::open(&self.folder).await?;
    tracing::info!("Node {} runs", hex(&self.network.public_key()));
    if !self.log_invite() {
      tracing::warn!(
        "Peers cannot call this node yet: no relay in network.relays answered, and it shows no address of its own"
      );
    }
    let changed = Arc::clone(&self.changed);
    let stopping = Arc::new(Notify::new());
    let node = Arc::new(self);
    let mounts = Arc::new(Mounts::default());
    if let Some(guests) = &node.guests {
      guests.open(&node);
    }
    let telling_guests = node.guests.as_ref().map(|guests| {
      let guests = Arc::clone(guests);
      tokio::spawn(guests.tell(node.changes()))
    });
    let control = tokio::spawn(control.serve(
      Arc::clone(&node),
      Arc::clone(&changed),
      Arc::clone(&stopping),
      Arc::clone(&mounts),
    ));
    let surveying = tokio::spawn(Arc::clone(&node).finish_surveys());
    let connected = Arc::clone(&node);
    let round_due = Arc::clone(&changed);
    let relay_waited = tokio::time::timeout(Duration::ZERO, node.network.online()).await;
    let connecting = tokio::spawn(async move {
      if relay_waited.is_err() {
        connected.network.online().await;
        tracing::info!("A relay answered");
        connected.log_invite();
        round_due.notify_one();
      }
    });
    // A change that arrives during a round waits for the next one.
    *lock(&node.watch) =
      FolderWatch::start(node.config().folders(), &node.folder, Arc::clone(&changed));
    let mut ticks = tokio::time::interval(interval);
    // After a round that took many intervals the node rests for one, too.
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    tokio::pin!(stop);
    let ran = loop {
      tokio::select! {
        _ = ticks.tick() => {}
        () = changed.notified() => {}
        () = &mut stop => break Ok(()),
      }
      // In a task of its own, since a round may keep its thread busy.
      let began = std::time::Instant::now();
      let announcing = tokio::spawn(Arc::clone(&node).keep_announced(interval));
      // A round may last for days. What it has fetched or published is kept
      // as it goes, so breaking it off loses only what is under way.
      let round = tokio::select! {
        round = node.upkeep() => Some(round),
        () = &mut stop => None,
      };
      announcing.abort();
      let _ = announcing.await;
      let Some(round) = round else {
        break Ok(());
      };
      match round {
        Ok(report) => {
          let seconds = began.elapsed().as_secs_f32();
          let (synced, failed) = (report.synced.len(), report.failed.len());
          let contacts = node.network.dht().contacts();
          tracing::debug!(seconds, synced, failed, contacts, "A round of upkeep ended");
          node.touch();
          after_round(&report);
        }
        Err(e) => break Err(e),
      }
    };
    if let Some(guests) = &node.guests {
      guests.close();
    }
    if let Some(telling) = telling_guests {
      telling.abort();
      let _ = telling.await;
    }
    surveying.abort();
    let _ = surveying.await;
    connecting.abort();
    let _ = connecting.await;
    node.publisher.stop();
    stopping.notify_one();
    let _ = control.await;
    let _ = tokio::task::spawn_blocking(move || mounts.clear()).await;
    ran?;
    // Reads a mount began hold the node until they are answered.
    let released = async {
      while Arc::strong_count(&node) > 1 {
        tokio::time::sleep(Duration::from_millis(20)).await;
      }
    };
    let _ = tokio::time::timeout(RELEASE_TIMEOUT, released).await;
    let node = Arc::try_unwrap(node)
      .map_err(|_| NodeError::Unavailable("a control request still holds the node".into()))?;
    let store = Arc::downgrade(&node.store);
    node.shutdown().await?;
    // Threads that finish a piece of work keep the store open until then.
    let closed = async {
      while store.strong_count() > 0 {
        tokio::time::sleep(Duration::from_millis(20)).await;
      }
    };
    let _ = tokio::time::timeout(RELEASE_TIMEOUT, closed).await;
    tracing::info!("The node stopped");
    Ok(())
  }

  /// Saves the peer cache and closes every connection.
  pub async fn shutdown(self) -> Result<(), NodeError> {
    save_peers(
      &self.folder.join(PEERS_FILE),
      &self.network.dht().snapshot(),
    )?;
    self.bittorrent().stop().await;
    self.network.shutdown().await?;
    Ok(())
  }
}

fn hex(bytes: &[u8]) -> String {
  bytes.iter().map(|b| format!("{b:02x}")).collect()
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
      crate::ownership::write_secret(path, &key)?;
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
