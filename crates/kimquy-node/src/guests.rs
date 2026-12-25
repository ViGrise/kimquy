//! What a node shows to guests: people who open its page without an access
//! token. Guests see the catalogs with `guest.show` and may download what
//! `guest.downloads` offers; everything else of the node stays out of these
//! answers. They come from a list kept in memory that is built once per
//! version of a catalog, so many guests cost little.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use kimquy_catalog::{CatalogId, CatalogKind, Record};
use kimquy_content::ContentId;
use kimquy_search::{HitKind, Search, SearchError, SearchIndex};
use tokio::runtime::Handle;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::listing::page;
use crate::mount::{FileReader, open_file};
use crate::{
  GuestDownloads, Node, NodeConfig, NodeError, Overview, SEARCH_FOLDER, Spread, Subfolder, lock,
};

/// How long the health of a catalog is told before its holders are asked
/// again.
const HEALTH_AGE: Duration = Duration::from_secs(15 * 60);

/// How long what is told of the node itself is kept.
const OVERVIEW_AGE: Duration = Duration::from_secs(60);

/// The least time between two looks at whether guests see something else.
const TELL_EVERY: Duration = Duration::from_secs(5);

/// Most pages of guests that are told of changes. Others look by themselves.
const MOST_LISTENING: u64 = 500;

/// Most files a search returns.
const HITS: usize = 50;

/// Most files one call of [`Guests::newest`] looks at for ones it may offer.
const MOST_LOOKED_AT: usize = 2000;

/// Why a guest gets no answer.
#[derive(Debug, thiserror::Error)]
pub enum GuestError {
  /// The node does not show this to guests, or has no such thing.
  #[error("this page shows no such catalog or file")]
  NotShown,
  /// Guests may see the file and not download it.
  #[error("this file is not offered for download here")]
  NotOffered,
  /// As many downloads run as `guest.downloads_at_once` allows.
  #[error("too many downloads run at the moment; try again in a while")]
  Busy,
  /// The node is starting or stopping.
  #[error("the node is away for a moment")]
  Away,
  /// The node failed, for a reason its operator should know.
  #[error(transparent)]
  Node(#[from] NodeError),
}

/// A catalog as guests see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestCatalog {
  /// The catalog.
  pub catalog: CatalogId,
  /// Its name.
  pub name: String,
  /// What it holds.
  pub description: Option<String>,
  /// Address for copyright complaints.
  pub contact: String,
  /// Home page of its publisher.
  pub homepage: Option<String>,
  /// Main languages, as BCP 47 tags.
  pub languages: Vec<String>,
  /// Files it lists.
  pub files: u64,
  /// Their size in bytes.
  pub bytes: u64,
  /// The files guests may download.
  pub downloads: GuestDownloads,
}

/// A file as guests see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestFile {
  /// The catalog that lists it.
  pub catalog: CatalogId,
  /// The file.
  pub content: ContentId,
  /// Its path in the catalog.
  pub path: String,
  /// Its title.
  pub title: String,
  /// Its license id.
  pub license: String,
  /// Credit the license asks to show.
  pub attribution: Option<String>,
  /// Its size in bytes.
  pub size: u64,
  /// Whether a guest may download it.
  pub offered: bool,
}

/// A file with all that its publisher says of it, for programs that read
/// catalogs.
#[derive(Debug, Clone)]
pub struct GuestRecord {
  /// The catalog that lists it.
  pub catalog: CatalogId,
  /// What the catalog says of the file.
  pub record: Arc<Record>,
  /// Whether a guest may download it.
  pub offered: bool,
}

/// A place in the files of a catalog by time: when the entry was published, and
/// the file.
pub type ByTime = (u64, ContentId);

/// A page of what one folder of a catalog holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestFolder {
  /// The folders directly in it.
  pub folders: Vec<Subfolder>,
  /// The files directly in it.
  pub files: Vec<GuestFile>,
  /// What to pass over for the next page, when more follows.
  pub next: Option<u64>,
}

/// How safe the files of a catalog are, without who holds them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestHealth {
  /// Nodes that hold the catalog.
  pub holders: u64,
  /// Shards of a group, each on a node of its own when all is well.
  pub shards_per_group: u32,
  /// Files checked so far.
  pub checked: u64,
  /// How many of them have enough live shards.
  pub spread: Spread,
}

/// What guests see of the node itself. What the operator does not show is
/// `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GuestNode {
  /// The node at a glance (`guest.show_node`).
  pub about: Option<AboutNode>,
  /// Where the nodes it knows are (`guest.show_map`).
  pub map: Option<GuestMap>,
  /// Its invite, once peers can reach it (`guest.show_invite`).
  pub invite: Option<String>,
}

/// A node at a glance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AboutNode {
  /// Its public key.
  pub public_key: [u8; 32],
  /// Bytes its store takes for catalogs.
  pub used: u64,
  /// Nodes it knows.
  pub contacts: u64,
}

/// The nodes a node knows, by country alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestMap {
  /// The country of the node itself.
  pub country: Option<String>,
  /// How many nodes it knows in each country, by ISO 3166-1 alpha-2 code.
  pub countries: BTreeMap<String, u64>,
  /// Nodes it knows whose country it does not know: they show no address of
  /// their own, or the node has no IP data.
  pub unplaced: u64,
}

/// Folders inside each other that guests can open.
const MAX_DEPTH: usize = 64;

/// What a folder of a catalog holds, by name.
#[derive(Default)]
struct Contents {
  folders: Vec<Subfolder>,
  files: Vec<Arc<Record>>,
}

/// A catalog as it was built for guests.
struct Shown {
  /// What it was built from: the head, what the operator approved, and the
  /// blocklist.
  state: Vec<u8>,
  about: GuestCatalog,
  folders: HashMap<String, Contents>,
  files: HashMap<ContentId, Arc<Record>>,
  /// The files, those whose entries were published first in front.
  by_time: Vec<ByTime>,
}

impl Shown {
  /// Reads `catalog` from `node`; `None` when it is no catalog of files or
  /// the node has not synced it.
  fn build(node: &Node, catalog: CatalogId, state: Vec<u8>) -> Result<Option<Self>, NodeError> {
    let Some((verified, view)) = node.accepted(catalog)? else {
      return Ok(None);
    };
    let mut folders: HashMap<String, Contents> = HashMap::from([(String::new(), <_>::default())]);
    let mut below: HashMap<String, (u64, u64)> = HashMap::new();
    let mut files = HashMap::new();
    let mut bytes = 0_u64;
    for (_, listed) in view.iter() {
      let record = Arc::new(listed.entry.clone());
      if node.blocks(&record.content_id) {
        continue;
      }
      bytes = bytes.saturating_add(record.size);
      // Each level costs a copy of the path so far, which a publisher may have
      // made deep to fill the memory.
      for (at, _) in record.path.match_indices('/').take(MAX_DEPTH) {
        let (count, size) = below.entry(record.path[..at].to_string()).or_default();
        *count += 1;
        *size = size.saturating_add(record.size);
      }
      let folder = split(&record.path).0.to_string();
      files.insert(record.content_id, Arc::clone(&record));
      folders.entry(folder).or_default().files.push(record);
    }
    for (path, (files, bytes)) in below {
      let (parent, name) = split(&path);
      let folder = Subfolder {
        name: name.to_string(),
        files,
        bytes,
      };
      folders
        .entry(parent.to_string())
        .or_default()
        .folders
        .push(folder);
    }
    for contents in folders.values_mut() {
      let by_name = |name: &str| (name.to_lowercase(), name.to_string());
      contents.folders.sort_by_cached_key(|f| by_name(&f.name));
      contents
        .files
        .sort_by_cached_key(|f| (by_name(split(&f.path).1), f.content_id.0));
    }
    let mut by_time: Vec<ByTime> = files.values().map(|r| (r.time, r.content_id)).collect();
    by_time.sort_unstable_by_key(|(time, content)| (*time, content.0));
    let header = verified.header;
    Ok(Some(Self {
      by_time,
      state,
      about: GuestCatalog {
        catalog,
        name: header.name,
        description: header.description,
        contact: header.contact,
        homepage: header.homepage,
        languages: header.languages,
        files: files.len() as u64,
        bytes,
        downloads: GuestDownloads::None,
      },
      folders,
      files,
    }))
  }
}

/// The folder of a path, empty for the top one, and the name in it.
fn split(path: &str) -> (&str, &str) {
  path.rsplit_once('/').unwrap_or(("", path))
}

/// The health of a catalog as it was last asked, and the asking under way.
#[derive(Default)]
struct Health {
  known: Option<(Instant, GuestHealth)>,
  asking: Option<JoinHandle<()>>,
}

/// Answers guests from a running node. It holds the node weakly, so guests
/// never keep it from shutting down. Methods that read files block.
#[derive(Default)]
pub struct Guests {
  node: Mutex<Weak<Node>>,
  shown: Mutex<HashMap<CatalogId, Arc<Shown>>>,
  health: Mutex<HashMap<CatalogId, Health>>,
  /// The overview of the node, and when it was read.
  overview: Mutex<Option<(Instant, Arc<Overview>)>>,
  total: Throttle,
  running: Arc<AtomicU64>,
  /// Counts the changes of what guests see; `None` once nothing answers.
  changes: watch::Sender<Option<u64>>,
  listening: Arc<AtomicU64>,
}

/// Tells one guest's page of changes, until it is dropped.
pub struct GuestChanges {
  changes: watch::Receiver<Option<u64>>,
  _slot: Slot,
}

impl GuestChanges {
  /// Waits for the next change; `None` once the node stops.
  pub async fn next(&mut self) -> Option<()> {
    self.changes.changed().await.ok()?;
    self.changes.borrow_and_update().map(|_| ())
  }
}

impl Guests {
  /// Answers from `node` from now on.
  pub(crate) fn open(&self, node: &Arc<Node>) {
    *lock(&self.node) = Arc::downgrade(node);
    self.changes.send_replace(Some(0));
  }

  /// Stops answering, and lets go of the node.
  pub(crate) fn close(&self) {
    *lock(&self.node) = Weak::new();
    self.changes.send_replace(None);
    *lock(&self.overview) = None;
    for (_, health) in lock(&self.health).drain() {
      if let Some(asking) = health.asking {
        asking.abort();
      }
    }
  }

  /// What tells a page when guests see something else, for as many pages as
  /// may listen side by side.
  pub fn listen(&self) -> Result<GuestChanges, GuestError> {
    let slot = Slot::take(&self.listening, MOST_LISTENING)?;
    Ok(GuestChanges {
      changes: self.changes.subscribe(),
      _slot: slot,
    })
  }

  /// Tells the pages that listen when guests see something else, after what
  /// `changes` tells of the node. The other work of the node stays its own:
  /// guests learn neither that it happened nor when.
  pub(crate) async fn tell(self: Arc<Self>, mut changes: watch::Receiver<u64>) {
    let mut seen = None;
    loop {
      let guests = Arc::clone(&self);
      let now = tokio::task::spawn_blocking(move || guests.version()).await;
      if let Ok(Ok(now)) = now
        && seen.replace(now) != Some(now)
      {
        self
          .changes
          .send_modify(|count| *count = count.map(|n| n.wrapping_add(1)));
      }
      tokio::time::sleep(TELL_EVERY).await;
      if changes.changed().await.is_err() {
        return;
      }
    }
  }

  /// Stands for all that decides which catalogs and files guests see, and which
  /// they may download, without reading the files.
  fn version(&self) -> Result<blake3::Hash, GuestError> {
    let node = self.node()?;
    let config = node.config();
    let mut hasher = blake3::Hasher::new();
    hasher.update(&node.blocklist_revision().to_be_bytes());
    let held: BTreeSet<CatalogId> = node.held()?.into_iter().collect();
    for catalog in held {
      if !config.enabled("guest.show", catalog)? {
        continue;
      }
      hasher.update(&catalog.0);
      if let Some(head) = node.catalogs().head(&catalog)? {
        hasher.update(&head.encode().map_err(NodeError::from)?);
      }
      hasher.update(&node.approval(catalog));
      hasher.update(&[config.guest_downloads(catalog)? as u8]);
    }
    Ok(hasher.finalize())
  }

  fn node(&self) -> Result<Arc<Node>, GuestError> {
    lock(&self.node).upgrade().ok_or(GuestError::Away)
  }

  /// What the node calls itself (`network.name`).
  pub fn name(&self) -> Option<String> {
    self.node().ok()?.config().node_name().ok().flatten()
  }

  /// What the operator shows of the node itself.
  pub fn about_node(&self, runtime: &Handle) -> Result<GuestNode, GuestError> {
    let node = self.node()?;
    let config = node.config();
    let (about, map, invite) = (
      config.shows_guests("guest.show_node")?,
      config.shows_guests("guest.show_map")?,
      config.shows_guests("guest.show_invite")?,
    );
    if !(about || map || invite) {
      return Ok(GuestNode::default());
    }
    let overview = self.overview(&node)?;
    Ok(GuestNode {
      about: about.then(|| AboutNode {
        public_key: overview.public_key,
        used: overview.catalogs.iter().map(|c| c.used).sum(),
        contacts: overview.contacts,
      }),
      map: map.then(|| GuestMap {
        country: runtime.block_on(node.own_location()).country,
        countries: overview.contact_countries.clone(),
        unplaced: overview
          .contacts
          .saturating_sub(overview.contact_countries.values().sum()),
      }),
      invite: overview.invite.clone().filter(|_| invite),
    })
  }

  /// Whether the operator shows anything of the node itself.
  pub fn shows_node(&self) -> bool {
    let Ok(node) = self.node() else { return false };
    let config = node.config();
    ["guest.show_node", "guest.show_map", "guest.show_invite"]
      .iter()
      .any(|name| config.shows_guests(name).unwrap_or(false))
  }

  /// The overview, read at most once per [`OVERVIEW_AGE`], since it goes
  /// through the store.
  fn overview(&self, node: &Node) -> Result<Arc<Overview>, GuestError> {
    let mut known = lock(&self.overview);
    if let Some((at, overview)) = &*known
      && at.elapsed() < OVERVIEW_AGE
    {
      return Ok(Arc::clone(overview));
    }
    let overview = Arc::new(node.overview()?);
    *known = Some((Instant::now(), Arc::clone(&overview)));
    Ok(overview)
  }

  /// `catalog` as guests see it now.
  fn shown(&self, node: &Node, catalog: CatalogId) -> Result<Arc<Shown>, GuestError> {
    if !node.config().enabled("guest.show", catalog)? || !node.held()?.contains(&catalog) {
      return Err(GuestError::NotShown);
    }
    let head = node.catalogs().head(&catalog)?;
    let head = head.ok_or(GuestError::NotShown)?;
    let mut state = head.encode().map_err(NodeError::from)?;
    state.extend(node.approval(catalog));
    state.extend(node.blocklist_revision().to_be_bytes());
    let mut shown = lock(&self.shown);
    if let Some(known) = shown.get(&catalog)
      && known.state == state
    {
      return Ok(Arc::clone(known));
    }
    let kind = head.verify().map_err(NodeError::from)?.0.header.kind;
    if kind != CatalogKind::Content {
      return Err(GuestError::NotShown);
    }
    let built = Shown::build(node, catalog, state)?.ok_or(GuestError::NotShown)?;
    let built = Arc::new(built);
    shown.insert(catalog, Arc::clone(&built));
    Ok(built)
  }

  /// The catalogs guests see, by name.
  pub fn catalogs(&self) -> Result<Vec<GuestCatalog>, GuestError> {
    let node = self.node()?;
    let held: BTreeSet<CatalogId> = node.held()?.into_iter().collect();
    let mut catalogs = Vec::new();
    for catalog in held {
      match self.shown(&node, catalog) {
        Ok(shown) => catalogs.push(GuestCatalog {
          downloads: node.config().guest_downloads(catalog)?,
          ..shown.about.clone()
        }),
        Err(GuestError::NotShown) => {}
        Err(e) => return Err(e),
      }
    }
    catalogs.sort_by_cached_key(|c| (c.name.to_lowercase(), c.catalog));
    Ok(catalogs)
  }

  /// What the folder `path` of `catalog` holds after its first `skip`
  /// folders and files. The empty path is the top folder.
  pub fn folder(
    &self,
    catalog: CatalogId,
    path: &str,
    skip: u64,
  ) -> Result<GuestFolder, GuestError> {
    let node = self.node()?;
    let shown = self.shown(&node, catalog)?;
    let contents = shown.folders.get(path).ok_or(GuestError::NotShown)?;
    let (folders, files, more) = page(contents.folders.len(), contents.files.len(), skip);
    let next = skip.saturating_add((folders.len() + files.len()) as u64);
    let files = contents.files[files].iter();
    Ok(GuestFolder {
      folders: contents.folders[folders].to_vec(),
      files: files
        .map(|record| file(&node, catalog, record))
        .collect::<Result<_, _>>()?,
      next: more.then_some(next),
    })
  }

  /// The files that match `text`, the best first, in `only` or in every
  /// catalog guests see.
  pub fn search(&self, text: &str, only: Option<CatalogId>) -> Result<Vec<GuestFile>, GuestError> {
    let node = self.node()?;
    let found = self.found(&node, text, only)?;
    let files = found.iter();
    files
      .map(|(catalog, record)| file(&node, *catalog, record))
      .collect()
  }

  /// The same matches as [`Guests::search`], with all that is said of them.
  pub fn search_records(&self, text: &str) -> Result<Vec<GuestRecord>, GuestError> {
    let node = self.node()?;
    let found = self.found(&node, text, None)?;
    found
      .into_iter()
      .map(|(catalog, record)| described(&node, catalog, record))
      .collect()
  }

  /// The files of `catalog` whose entries were published in the seconds
  /// `times`, the first in front: at most `most` of them, those after the place
  /// `after`.
  pub fn records(
    &self,
    catalog: CatalogId,
    times: RangeInclusive<u64>,
    after: Option<ByTime>,
    most: usize,
  ) -> Result<Vec<GuestRecord>, GuestError> {
    let node = self.node()?;
    let shown = self.shown(&node, catalog)?;
    let start = shown.by_time.partition_point(|(time, content)| {
      time < times.start() || after.is_some_and(|(at, last)| (*time, content.0) <= (at, last.0))
    });
    shown.by_time[start..]
      .iter()
      .take_while(|(time, _)| time <= times.end())
      .take(most)
      .filter_map(|(_, content)| shown.files.get(content))
      .map(|record| described(&node, catalog, Arc::clone(record)))
      .collect()
  }

  /// The newest files of `catalog`, those before the place `before`: at most
  /// `most` that guests may download. Also returns the place where the next
  /// page begins, when more follows.
  pub fn newest(
    &self,
    catalog: CatalogId,
    before: Option<ByTime>,
    most: usize,
  ) -> Result<(Vec<GuestRecord>, Option<ByTime>), GuestError> {
    let node = self.node()?;
    let shown = self.shown(&node, catalog)?;
    let end = before.map_or(shown.by_time.len(), |(at, last)| {
      let place = (at, last.0);
      shown
        .by_time
        .partition_point(|(time, content)| (*time, content.0) < place)
    });
    let mut files = Vec::new();
    let mut last = None;
    for place in shown.by_time[..end].iter().rev().take(MOST_LOOKED_AT) {
      if files.len() == most {
        break;
      }
      last = Some(*place);
      if let Some(record) = shown.files.get(&place.1) {
        let described = described(&node, catalog, Arc::clone(record))?;
        if described.offered {
          files.push(described);
        }
      }
    }
    // The next page begins before the last file looked at.
    Ok((
      files,
      last.filter(|last| shown.by_time.first() != Some(last)),
    ))
  }

  /// The record of the file `content` in `catalog`.
  pub fn record(&self, catalog: CatalogId, content: ContentId) -> Result<GuestRecord, GuestError> {
    let node = self.node()?;
    let shown = self.shown(&node, catalog)?;
    let record = shown.files.get(&content).ok_or(GuestError::NotShown)?;
    described(&node, catalog, Arc::clone(record))
  }

  /// The files that match `text`, the best first, with their catalogs.
  fn found(
    &self,
    node: &Node,
    text: &str,
    only: Option<CatalogId>,
  ) -> Result<Vec<(CatalogId, Arc<Record>)>, GuestError> {
    let folder = node.folder().join(SEARCH_FOLDER);
    if !folder.exists() {
      return Ok(Vec::new());
    }
    let index = SearchIndex::open_read_only(&folder).map_err(unsearchable)?;
    let catalogs = match only {
      Some(catalog) => vec![catalog],
      None => self.catalogs()?.iter().map(|c| c.catalog).collect(),
    };
    let mut found = Vec::new();
    for catalog in catalogs {
      let shown = self.shown(node, catalog)?;
      let search = Search {
        text: text.into(),
        catalog: Some(catalog),
        limit: HITS,
        ..Search::default()
      };
      for hit in index.search(&search).map_err(unsearchable)? {
        // The index may lag behind what guests see.
        if let HitKind::File { content_id, .. } = &hit.kind
          && let Ok(content) = content_id.parse()
          && let Some(record) = shown.files.get(&content)
        {
          found.push((hit.score, catalog, Arc::clone(record)));
        }
      }
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found.truncate(HITS);
    let files = found.into_iter();
    Ok(
      files
        .map(|(_, catalog, record)| (catalog, record))
        .collect(),
    )
  }

  /// How safe the files of `catalog` are, as far as it is known.
  pub fn health(&self, catalog: CatalogId) -> Result<Option<GuestHealth>, GuestError> {
    let node = self.node()?;
    self.shown(&node, catalog)?;
    let health = lock(&self.health);
    Ok(
      health
        .get(&catalog)
        .and_then(|h| h.known.as_ref())
        .map(|(_, health)| health.clone()),
    )
  }

  /// Asks for the health of `catalog` when what is known is old. That takes
  /// a while and burdens its holders, so it happens in the background and at
  /// most once per [`HEALTH_AGE`], however many guests look.
  pub fn refresh_health(self: &Arc<Self>, catalog: CatalogId, runtime: &Handle) {
    let Ok(node) = self.node() else { return };
    let mut all = lock(&self.health);
    let health = all.entry(catalog).or_default();
    let asked = health.asking.as_ref().is_some_and(|a| !a.is_finished());
    let fresh = health
      .known
      .as_ref()
      .is_some_and(|(at, _)| at.elapsed() < HEALTH_AGE);
    if asked || fresh {
      return;
    }
    let guests = Arc::downgrade(self);
    health.asking = Some(runtime.spawn(async move {
      let Ok(status) = node.status(catalog).await else {
        return;
      };
      drop(node);
      let known = GuestHealth {
        holders: status.holders.len() as u64,
        shards_per_group: status.shards_per_group,
        checked: status.checked(),
        spread: status.spread,
      };
      if let Some(guests) = guests.upgrade()
        && let Some(health) = lock(&guests.health).get_mut(&catalog)
      {
        health.known = Some((Instant::now(), known));
      }
    }));
  }

  /// Opens the file `content` of `catalog` for a download, when guests may
  /// have it and not too many downloads run.
  pub fn download(
    self: &Arc<Self>,
    catalog: CatalogId,
    content: ContentId,
    runtime: &Handle,
  ) -> Result<GuestDownload, GuestError> {
    let node = self.node()?;
    let shown = self.shown(&node, catalog)?;
    let record = shown.files.get(&content).ok_or(GuestError::NotShown)?;
    if !file(&node, catalog, record)?.offered {
      return Err(GuestError::NotOffered);
    }
    let slot = Slot::take(&self.running, node.config().guest_downloads_at_once()?)?;
    let reader = open_file(&node, runtime, catalog, record)?;
    Ok(GuestDownload {
      name: split(&record.path).1.to_string(),
      size: record.size,
      reader,
      pace: GuestPace {
        guests: Arc::clone(self),
        own: Arc::default(),
      },
      _slot: slot,
    })
  }
}

fn unsearchable(e: SearchError) -> GuestError {
  GuestError::Node(NodeError::Unavailable(e.to_string()))
}

fn described(
  node: &Node,
  catalog: CatalogId,
  record: Arc<Record>,
) -> Result<GuestRecord, GuestError> {
  Ok(GuestRecord {
    catalog,
    offered: file(node, catalog, &record)?.offered,
    record,
  })
}

/// `record` as guests see it.
fn file(node: &Node, catalog: CatalogId, record: &Record) -> Result<GuestFile, GuestError> {
  let config: Arc<NodeConfig> = node.config();
  let whole = || -> Result<bool, NodeError> {
    let path = node.store().whole_file_path(record.content_id);
    Ok(
      path
        .map_err(|e| NodeError::Unavailable(e.to_string()))?
        .is_some(),
    )
  };
  let offered = !node.blocks(&record.content_id)
    && match config.guest_downloads(catalog)? {
      GuestDownloads::None => false,
      GuestDownloads::Whole => whole()?,
      // Files are fetched for guests under the licenses the node replicates.
      GuestDownloads::All => config.allows(catalog, &record.license)? || whole()?,
    };
  Ok(GuestFile {
    catalog,
    content: record.content_id,
    path: record.path.clone(),
    title: record.title.clone(),
    license: record.license.id().to_string(),
    attribution: record.attribution.clone(),
    size: record.size,
    offered,
  })
}

/// A file a guest downloads.
pub struct GuestDownload {
  /// Its file name.
  pub name: String,
  /// Its size in bytes.
  pub size: u64,
  reader: FileReader,
  pace: GuestPace,
  _slot: Slot,
}

impl GuestDownload {
  /// Reads up to `length` bytes at `offset`; fewer only at the end of the
  /// file. Blocks, on the network for a file the node does not keep.
  pub fn read_at(&mut self, offset: u64, length: usize) -> io::Result<Vec<u8>> {
    self.reader.read_at(offset, length)
  }

  /// What keeps the download to the rates of the configuration.
  pub fn pace(&self) -> GuestPace {
    self.pace.clone()
  }
}

/// Keeps one download to `guest.download_rate`, and all of them together to
/// `guest.total_rate`, as the configuration has them at the time.
#[derive(Clone)]
pub struct GuestPace {
  guests: Arc<Guests>,
  own: Arc<Throttle>,
}

impl GuestPace {
  /// Waits until `bytes` may be sent.
  pub async fn spend(&self, bytes: u64) {
    let rates = self.guests.node().map(|node| node.config().guest_rates());
    let Ok(Ok((total, own))) = rates else { return };
    let wait = self
      .own
      .delay(bytes, own)
      .max(self.guests.total.delay(bytes, total));
    if !wait.is_zero() {
      tokio::time::sleep(wait).await;
    }
  }
}

/// Spaces out what is sent so that it keeps to a rate, which may change.
#[derive(Default)]
struct Throttle(Mutex<Option<Instant>>);

impl Throttle {
  /// How long `bytes` have to wait at `rate` bytes per second; 0 is no limit.
  fn delay(&self, bytes: u64, rate: u64) -> Duration {
    if rate == 0 {
      return Duration::ZERO;
    }
    let now = Instant::now();
    let mut free = lock(&self.0);
    let start = free.map_or(now, |at| at.max(now));
    *free = Some(start + Duration::from_secs_f64(bytes as f64 / rate as f64));
    start - now
  }
}

/// One of the downloads that may run side by side, until it is dropped.
struct Slot(Arc<AtomicU64>);

impl Slot {
  fn take(running: &Arc<AtomicU64>, most: u64) -> Result<Self, GuestError> {
    let slot = Self(Arc::clone(running));
    // Counted first, so two guests never take the last place both; dropping
    // the slot gives it back.
    if running.fetch_add(1, Ordering::AcqRel) < most {
      Ok(slot)
    } else {
      Err(GuestError::Busy)
    }
  }
}

impl Drop for Slot {
  fn drop(&mut self) {
    self.0.fetch_sub(1, Ordering::AcqRel);
  }
}
