//! Publish folders: the node publishes the files under each folder into a
//! catalog it publishes, signed and licensed, and serves them from where
//! they are (runtime invariant 7). A scan runs every upkeep round, and soon after
//! a change the system reports; a file is hashed again only when its size or modification time changed.

pub(crate) mod settings;
mod walk;
mod watch;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use kimquy_catalog::{Branch, CatalogId, PublisherParams, RemovalReason, SourceRef};
use kimquy_content::ContentId;
use kimquy_store::{LinkedFile, Owner, Store};

pub(crate) use settings::read_folders;
pub use settings::{FileSettings, PublishFolder, Retire, SIDECAR_SUFFIX};
pub use walk::IGNORE_FILE;
pub(crate) use watch::FolderWatch;

use crate::node::MAX_LISTED;
use crate::publish::kept_torrent;
use crate::{FileInfo, NewFile, NodeError, Placing, Publisher, lock, parallel};

/// File names in a report: how many there are, and the first
/// [`MAX_LISTED`] of them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Names {
  /// How many files.
  pub total: u64,
  /// The first of them, as paths relative to the folder.
  pub first: Vec<String>,
}

impl Names {
  fn push(&mut self, name: String) {
    self.total += 1;
    if self.first.len() < MAX_LISTED {
      self.first.push(name);
    }
  }
}

/// What a scan of one publish folder found or did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderReport {
  /// The folder.
  pub path: PathBuf,
  /// The catalog its files enter.
  pub catalog: CatalogId,
  /// Why the folder was not scanned, such as a folder that is missing or a
  /// catalog this node does not publish.
  pub error: Option<String>,
  /// Files published as they are.
  pub unchanged: u64,
  /// Files published or updated by this scan.
  pub published: Names,
  /// New or changed files, checked at the node's next upkeep round.
  pub waiting: Names,
  /// Files without a license, which stay unpublished.
  pub pending: Names,
  /// Published files that left the folder; removed from the catalog when
  /// the folder's `on_delete` is `unpublish`.
  pub left: Names,
  /// Files left out, each with the reason: the same content as another
  /// file, removed with `kimquy unpublish`, on the
  /// node's blocklist, still being written, or
  /// failing to publish.
  pub skipped: Names,
}

/// Most files, and most bytes, that a scan publishes in one version of the
/// catalog. A node stopped during a long scan has published every version
/// signed until then.
const BATCH_FILES: usize = 256;
const BATCH_BYTES: u64 = 16 << 30;

/// A new or changed file a scan publishes.
struct Candidate<'a> {
  file: &'a Path,
  name: String,
  stamp: (u64, u64),
  info: FileInfo,
  encoding: PublisherParams,
  /// What the store serves from this path.
  linked: Option<ContentId>,
}

/// The size and modification time of a file, and its ContentID then.
type Hashed = ((u64, u64), ContentId);

/// The publish folders of a node.
#[derive(Clone)]
pub struct PublishFolders {
  /// Shared by every clone, so a reloaded configuration reaches them all.
  folders: Arc<Mutex<Vec<PublishFolder>>>,
  store_folder: PathBuf,
  store: Arc<Store>,
  publisher: Publisher,
  hashes: Arc<Mutex<HashMap<PathBuf, Hashed>>>,
}

impl PublishFolders {
  /// The publish folders `folders` of the node whose store folder is
  /// `store_folder`.
  pub fn new(
    folders: Vec<PublishFolder>,
    store_folder: &Path,
    store: Arc<Store>,
    publisher: Publisher,
  ) -> Self {
    Self {
      folders: Arc::new(Mutex::new(folders)),
      store_folder: store_folder.to_path_buf(),
      store,
      publisher,
      hashes: Arc::default(),
    }
  }

  /// The folders scanned.
  pub fn folders(&self) -> Vec<PublishFolder> {
    lock(&self.folders).clone()
  }

  /// Scans `folders` from the next scan on.
  pub fn replace(&self, folders: Vec<PublishFolder>) {
    *lock(&self.folders) = folders;
  }

  /// Scans every folder. With `apply`, publishes new and changed files that
  /// have a license, and handles files that left; without it, only reports.
  /// A folder that cannot be scanned reports why and changes nothing.
  pub fn scan(&self, apply: bool) -> Result<Vec<FolderReport>, NodeError> {
    let linked = self
      .store
      .linked_files()
      .map_err(|e| NodeError::Unavailable(e.to_string()))?;
    let mut reports = Vec::new();
    for folder in &self.folders() {
      let mut report = FolderReport {
        path: folder.path.clone(),
        catalog: folder.catalog,
        error: None,
        unchanged: 0,
        published: Names::default(),
        waiting: Names::default(),
        pending: Names::default(),
        left: Names::default(),
        skipped: Names::default(),
      };
      if let Err(e) = self.scan_folder(folder, &linked, apply, &mut report) {
        report.error = Some(e.to_string());
      }
      reports.push(report);
    }
    Ok(reports)
  }

  fn scan_folder(
    &self,
    folder: &PublishFolder,
    linked: &[LinkedFile],
    apply: bool,
    report: &mut FolderReport,
  ) -> Result<(), NodeError> {
    // A missing folder, such as an unmounted drive, must not read as every
    // file having left it.
    if !folder.path.is_dir() {
      return Err(NodeError::Unavailable(format!(
        "{} is not a folder",
        folder.path.display()
      )));
    }
    // Linked files are kept under their canonical paths.
    let root = std::fs::canonicalize(&folder.path)?;
    // The store folder holds the node's keys and access tokens.
    if std::fs::canonicalize(&self.store_folder).is_ok_and(|store| root.starts_with(store)) {
      return Err(NodeError::Refused(format!(
        "{} belongs to the node's store folder, which holds its secret keys, so nothing in it is published",
        folder.path.display()
      )));
    }
    let branch = self.publisher.branch(folder.catalog)?;
    let defaults = self.publisher.defaults(folder.catalog)?;
    let here: HashMap<&Path, &LinkedFile> = linked
      .iter()
      .filter(|l| l.path.starts_with(&root))
      .map(|l| (l.path.as_path(), l))
      .collect();
    let files = walk::files(&root, &self.store_folder)?;
    // The place where a drive is mounted is an empty folder while it is away.
    if files.is_empty() && !here.is_empty() {
      return Err(NodeError::Unavailable(format!(
        "{} is empty, though {} files were published from it: if its drive is not mounted, mount it; to retire the files, remove the folder from the configuration and unpublish them",
        folder.path.display(),
        here.len()
      )));
    }
    let seen: HashSet<&Path> = files.iter().map(PathBuf::as_path).collect();
    // ContentIDs that a file of this folder serves, to the file.
    let mut claimed: HashMap<ContentId, String> = HashMap::new();
    // What the files that changed held before.
    let mut replaced: Vec<ContentId> = Vec::new();
    let (mut batch, mut bytes) = (Vec::new(), 0);
    for file in &files {
      self.publisher.check_running()?;
      let name = relative_name(&root, file);
      let settings = match settings::read_sidecar(file) {
        Ok(sidecar) => sidecar.over(&folder.defaults),
        Err(e) => {
          report.skipped.push(format!("{name}: {e}"));
          continue;
        }
      };
      // What is wrong with one file leaves the others alone.
      let read = || Ok::<_, NodeError>((settings.license()?, stamp(file)?, settings.sources()?));
      let (license, stamp, sources) = match read() {
        Ok((Some(license), stamp, sources)) => (license, stamp, sources),
        Ok((None, ..)) => {
          report.pending.push(name);
          continue;
        }
        Err(e) => {
          report.skipped.push(format!("{name}: {e}"));
          continue;
        }
      };
      let link = here.get(file.as_path());
      let info = FileInfo {
        path: name.clone(),
        title: settings.title.clone().unwrap_or_else(|| file_name(file)),
        media_type: None,
        license,
        attribution: settings.attribution.clone(),
        sources,
      };
      if let Some(link) = link.filter(|l| (l.size, l.mtime) == stamp) {
        claimed.insert(link.content, name.clone());
        let encoding = settings.encoding.over(&defaults);
        let torrent = Torrent {
          created: kept_torrent(&self.store_folder, link.content),
          wanted: encoding.create_torrent.unwrap_or(true),
        };
        if described(
          &branch,
          link.content,
          &info,
          settings.encoding.healing_threshold,
          &torrent,
        ) {
          report.unchanged += 1;
          continue;
        }
      }
      if !apply {
        report.waiting.push(name);
        continue;
      }
      bytes += stamp.0;
      batch.push(Candidate {
        file,
        name,
        stamp,
        info,
        encoding: settings.encoding,
        linked: link.map(|l| l.content),
      });
      if batch.len() >= BATCH_FILES || bytes >= BATCH_BYTES {
        bytes = 0;
        let batch = std::mem::take(&mut batch);
        replaced.extend(self.publish(folder, &branch, batch, &mut claimed, report)?);
      }
    }
    replaced.extend(self.publish(folder, &branch, batch, &mut claimed, report)?);
    // A file may have taken over what another one held.
    for old in replaced {
      if !claimed.contains_key(&old) {
        self.release(folder.catalog, old)?;
      }
    }
    for (path, link) in &here {
      if seen.contains(path) || claimed.contains_key(&link.content) {
        continue;
      }
      report.left.push(relative_name(&root, path));
      if apply {
        self.release(folder.catalog, link.content)?;
        if folder.on_delete == Retire::Unpublish {
          self.publisher.unpublish_file(
            folder.catalog,
            link.content,
            RemovalReason::Other,
            Some("removed from the publish folder".into()),
          )?;
        }
      }
    }
    Ok(())
  }

  /// Publishes `batch` in one version of the folder's catalog, whose branch
  /// was `branch` when the scan began. What keeps one file from being
  /// published leaves the others alone. Returns what the published files held
  /// before.
  fn publish(
    &self,
    folder: &PublishFolder,
    branch: &Branch,
    batch: Vec<Candidate<'_>>,
    claimed: &mut HashMap<ContentId, String>,
    report: &mut FolderReport,
  ) -> Result<Vec<ContentId>, NodeError> {
    let contents = parallel::map(self.publisher.threads(), &batch, |candidate| {
      self.publisher.check_running()?;
      self.hash(candidate.file, candidate.stamp)
    });
    self.publisher.check_running()?;
    let (mut files, mut names) = (Vec::new(), Vec::new());
    for (candidate, content) in batch.into_iter().zip(contents) {
      let name = candidate.name;
      let content = match content {
        Ok(Some(content)) => content,
        Ok(None) => {
          report.skipped.push(format!("{name}: still being written"));
          continue;
        }
        Err(e) => {
          report.skipped.push(format!("{name}: {e}"));
          continue;
        }
      };
      if let Some(other) = claimed.get(&content).filter(|other| **other != name) {
        report
          .skipped
          .push(format!("{name}: the same content as {other}"));
        continue;
      }
      if self.publisher.blocks(&content) {
        report
          .skipped
          .push(format!("{name}: on this node's blocklist"));
        continue;
      }
      if removed(branch, content) {
        report.skipped.push(format!(
          "{name}: removed from the catalog with kimquy unpublish"
        ));
        continue;
      }
      claimed.insert(content, name.clone());
      let replaces = candidate.linked.filter(|old| *old != content);
      files.push(NewFile {
        file: candidate.file.to_path_buf(),
        content: Some(content),
        info: candidate.info,
        placing: Placing {
          encoding: candidate.encoding,
          link: true,
          replaces,
          unpublish_replaced: folder.on_change == Retire::Unpublish,
        },
      });
      names.push((name, content, replaces));
    }
    let mut held_before = Vec::new();
    if files.is_empty() {
      return Ok(held_before);
    }
    // What a file held before stays published while another file has it.
    for file in &mut files {
      let old = file.placing.replaces;
      if old.is_some_and(|old| claimed.contains_key(&old)) {
        file.placing.unpublish_replaced = false;
      }
    }
    let published = self.publisher.publish_all(folder.catalog, files)?;
    for ((name, content, replaced), published) in names.into_iter().zip(published) {
      if let Err(e) = published {
        claimed.remove(&content);
        report.skipped.push(format!("{name}: {e}"));
        continue;
      }
      held_before.extend(replaced);
      report.published.push(name);
    }
    Ok(held_before)
  }

  /// The ContentID of `file`, from the cache while its size and
  /// modification time match. `None` when the file changed while it was
  /// read.
  fn hash(&self, file: &Path, stamp: (u64, u64)) -> Result<Option<ContentId>, NodeError> {
    if let Some((at, content)) = lock(&self.hashes).get(file)
      && *at == stamp
    {
      return Ok(Some(*content));
    }
    let content = ContentId::of_file(file).map_err(|e| NodeError::Unavailable(e.to_string()))?;
    if self::stamp(file)? != stamp {
      return Ok(None);
    }
    lock(&self.hashes).insert(file.to_path_buf(), (stamp, content));
    Ok(Some(content))
  }

  /// Stops serving `content` from the folder. The catalog's other holders
  /// keep their shards, and this node holds its own like any holder.
  fn release(&self, catalog: CatalogId, content: ContentId) -> Result<(), NodeError> {
    self
      .store
      .release(Owner(catalog.0), content)
      .map(drop)
      .map_err(|e| NodeError::Unavailable(e.to_string()))
  }
}

/// The torrent a node creates for a file it publishes.
struct Torrent {
  /// Its infohash, once created.
  created: Option<String>,
  /// Whether the file's record lists it (`bittorrent.create_torrent`).
  wanted: bool,
}

/// Whether the branch already lists `content` with `info`, the file's own
/// healing threshold, and the torrent the node creates if it is wanted.
fn described(
  branch: &Branch,
  content: ContentId,
  info: &FileInfo,
  threshold: Option<u16>,
  torrent: &Torrent,
) -> bool {
  branch.entries().get(&content.0).is_some_and(|record| {
    let is_created = |s: &SourceRef| s.scheme == "btih" && Some(&s.id) == torrent.created.as_ref();
    if torrent.wanted && !record.sources.iter().any(is_created) {
      return false;
    }
    let sources: Vec<_> = record
      .sources
      .iter()
      .filter(|s| info.sources.contains(s) || !(torrent.wanted && is_created(s)))
      .cloned()
      .collect();
    record.path == info.path
      && record.title == info.title
      && record.license == info.license
      && record.attribution == info.attribution
      && record.replication.healing_threshold == threshold
      && sources == info.sources
  })
}

/// Whether a tombstone other than a superseded version removed `content`
/// after its last record, so the folder does not publish it again.
fn removed(branch: &Branch, content: ContentId) -> bool {
  let Some(tombstone) = branch.tombstones().get(&content.0) else {
    return false;
  };
  tombstone.reason != RemovalReason::Superseded
    && branch
      .entries()
      .get(&content.0)
      .is_none_or(|record| record.time <= tombstone.time)
}

/// Size and modification time in nanoseconds, as the store records them.
fn stamp(path: &Path) -> Result<(u64, u64), NodeError> {
  let meta = std::fs::metadata(path)?;
  let mtime = meta
    .modified()?
    .duration_since(std::time::UNIX_EPOCH)
    .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX));
  Ok((meta.len(), mtime))
}

/// A file's path in its folder, with `/` between names, which is also its
/// path in the catalog.
fn relative_name(folder: &Path, file: &Path) -> String {
  file
    .strip_prefix(folder)
    .unwrap_or(file)
    .components()
    .map(|c| c.as_os_str().to_string_lossy())
    .collect::<Vec<_>>()
    .join("/")
}

fn file_name(file: &Path) -> String {
  file
    .file_name()
    .map(|n| n.to_string_lossy().into_owned())
    .unwrap_or_default()
}
