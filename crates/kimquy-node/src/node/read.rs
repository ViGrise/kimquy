//! Reading a file from the network: shards from the store, then from the
//! catalog's holders, then from external sources, rebuilt and checked
//! against the ContentID. A group that holders do not deliver within the
//! reader's patience (`sources.reader_wait`, `sources.reader_min_rate`) is
//! read from sources, and from holders again when no source answers.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use kimquy_bittorrent::infohash_of;
use kimquy_catalog::{CatalogId, Record};
use kimquy_content::{ContentId, OriginalWriter};
use kimquy_erasure::{GroupDecoder, LayoutRecord, ShardId, shard_size};
use kimquy_replicate::standing::LOST_FOR;
use kimquy_sources::SourceError;
use n0_future::{FuturesOrdered, FuturesUnordered, StreamExt};

use super::pace::Pace;
use super::reads::SharedReads;
use super::replicate::{Holders, Peers, of_group};
use super::{Flow, Node, now};
use crate::Scope;
use crate::config::SourcePurpose;
use crate::downloaded::mark_downloaded;
use crate::{NodeError, lock};

/// Where the shards of a read came from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReadReport {
  /// Shards from this node's store.
  pub from_store: u64,
  /// Shards from other holders.
  pub from_holders: u64,
  /// Groups rebuilt from external sources.
  pub from_sources: u64,
}

/// External sources return every shard of a group; this says which one did.
pub(super) struct FromSource {
  pub(super) name: String,
  pub(super) shards: Vec<Vec<u8>>,
}

/// What a read found so far.
#[derive(Default)]
struct Progress {
  report: ReadReport,
  /// Bytes of groups that came from a BitTorrent swarm.
  from_swarm: u64,
}

impl Progress {
  fn take(&mut self, source: FromSource, bytes: u64) -> Vec<Option<Vec<u8>>> {
    self.report.from_sources += 1;
    if source.name == "bittorrent" {
      self.from_swarm += bytes;
    }
    source.shards.into_iter().map(Some).collect()
  }

  fn add(&mut self, other: &Self) {
    self.report.from_store += other.report.from_store;
    self.report.from_holders += other.report.from_holders;
    self.report.from_sources += other.report.from_sources;
    self.from_swarm += other.from_swarm;
  }
}

/// The shards of a group by index, as many as its data shard count or more,
/// and where they came from.
type GroupShards = (Vec<Option<Vec<u8>>>, Progress);

/// Numbers the partial files of this process.
static PARTIALS: AtomicU64 = AtomicU64::new(0);

/// Shards of a file a reader may be fetching from one holder at a time.
const FROM_ONE_HOLDER: u32 = 16;
/// Most groups a reader fetches side by side.
const MOST_GROUPS: u64 = 32;

/// What a file is read for.
#[derive(Clone, Copy)]
pub(super) enum ReadFor<'a> {
  /// Someone who asked for it; the node shares it with others afterwards.
  Reader,
  /// The node itself, which keeps the file for its catalog. The bytes count
  /// at this pace.
  Keeping(&'a Pace),
}

impl ReadFor<'_> {
  fn purpose(self) -> SourcePurpose {
    match self {
      Self::Reader => SourcePurpose::Reading,
      Self::Keeping(_) => SourcePurpose::Healing,
    }
  }
}

/// What the groups of a file that are read side by side share.
struct Reading<'a> {
  purpose: ReadFor<'a>,
  peers: Peers<'a>,
  /// Held while a group is read from sources, some of which fetch the whole
  /// file for it.
  sources: tokio::sync::Mutex<()>,
}

impl<'a> Reading<'a> {
  fn new(node: &'a Node, purpose: ReadFor<'a>) -> Self {
    Self {
      purpose,
      peers: Peers::sharing(node, FROM_ONE_HOLDER, Flow::Reading),
      sources: tokio::sync::Mutex::new(()),
    }
  }
}

type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A file a catalog lists, with what reading its groups takes.
pub(crate) struct FoundFile {
  catalog: CatalogId,
  record: Record,
  pub(crate) layout: Arc<LayoutRecord>,
  holders: Holders,
}

fn unavailable(message: impl Into<String>) -> NodeError {
  NodeError::Unavailable(message.into())
}

impl Node {
  /// The catalog that lists `content`, and its record, among the catalogs
  /// the node keeps; a tombstoned file is listed by none. A file that waits
  /// for approval in every catalog that lists it is refused.
  fn find(&self, content: ContentId) -> Result<Option<(CatalogId, Record)>, NodeError> {
    let mut waits = None;
    for catalog in self.catalogs.known()? {
      let Ok(Some((_, view))) = self.catalogs.view::<Record>(&catalog) else {
        continue;
      };
      let Some(visible) = view.get(&content.0) else {
        continue;
      };
      let accepted = self.accepted(catalog)?;
      if accepted.is_some_and(|(_, view)| view.get(&content.0).is_some()) {
        return Ok(Some((catalog, visible.entry.clone())));
      }
      waits = Some(catalog);
    }
    match waits {
      Some(catalog) => Err(NodeError::Refused(format!(
        "{content} waits for your approval: catalog {catalog} is locked and added it later; see kimquy catalog review {catalog}"
      ))),
      None => Ok(None),
    }
  }

  /// Writes the file `content` to `out`, a path that must not exist. Every
  /// shard is checked against the layout record and the whole file against
  /// the ContentID before `out` appears. The node shares what it read where
  /// `sharing.reads` is on.
  pub async fn read(&self, content: ContentId, out: &Path) -> Result<ReadReport, NodeError> {
    self.read_file(content, out, ReadFor::Reader).await
  }

  /// [`Node::read`] for `purpose`.
  pub(super) async fn read_file(
    &self,
    content: ContentId,
    out: &Path,
    purpose: ReadFor<'_>,
  ) -> Result<ReadReport, NodeError> {
    if out.exists() {
      return Err(unavailable(format!("{} already exists", out.display())));
    }
    self.check_blocklist(&content)?;
    let (catalog, record) = self
      .find(content)?
      .ok_or_else(|| unavailable(format!("no catalog this node keeps lists {content}")))?;
    let file = self.locate(catalog, record).await?;
    // Another read may write to the same place at the same time.
    let number = PARTIALS.fetch_add(1, Ordering::Relaxed);
    let partial = PathBuf::from(format!(
      "{}.{}-{number}.kimquy-part",
      out.display(),
      std::process::id()
    ));
    let shared = if matches!(purpose, ReadFor::Reader) {
      self
        .sharing(file.catalog, &file.record)?
        .filter(|shared| shared.begin(file.catalog, &file.layout))
    } else {
      None
    };
    let read = self.read_into(&file, &partial, shared, purpose).await;
    if let Some(shared) = shared {
      let taken = read.as_ref().map_or(0, |progress| progress.from_swarm);
      // The reader has its file whether or not the node can share it.
      let _ = shared.finish(file.catalog, &file.layout, read.is_ok(), taken);
    }
    match read.map(|progress| progress.report) {
      Ok(report) => {
        if out.exists() {
          let _ = fs::remove_file(&partial);
          return Err(unavailable(format!("{} already exists", out.display())));
        }
        mark_downloaded(&partial);
        fs::rename(&partial, out)?;
        if let Some(shared) = shared {
          let _ = shared.keep_original(&file.layout, out);
        }
        Ok(report)
      }
      Err(e) => {
        let _ = fs::remove_file(&partial);
        Err(e)
      }
    }
  }

  /// Refuses a file on the node's blocklist.
  pub(crate) fn check_blocklist(&self, content: &ContentId) -> Result<(), NodeError> {
    if self.blocklist.contains(content) {
      return Err(NodeError::Refused(format!(
        "{content} is on this node's blocklist"
      )));
    }
    Ok(())
  }

  /// The layout and the holders of a file `catalog` lists with `record`.
  pub(crate) async fn locate(
    &self,
    catalog: CatalogId,
    record: Record,
  ) -> Result<FoundFile, NodeError> {
    let content = record.content_id;
    let defaults = self
      .catalogs
      .head(&catalog)?
      .ok_or_else(|| unavailable("the catalog's head is gone"))?
      .verify()?
      .0
      .header
      .defaults;
    let holders = self.holders(catalog, self.space(catalog)?, &defaults).await;
    let peers = Peers::new(self);
    let layout = self
      .layout(&peers, &holders, &record)
      .await?
      .ok_or_else(|| unavailable(format!("no holder has the layout record of {content}")))?;
    Ok(FoundFile {
      catalog,
      record,
      layout,
      holders,
    })
  }

  async fn read_into(
    &self,
    found: &FoundFile,
    partial: &Path,
    shared: Option<&SharedReads>,
    purpose: ReadFor<'_>,
  ) -> Result<Progress, NodeError> {
    let mut progress = Progress::default();
    let layout = &found.layout;
    let file = fs::OpenOptions::new()
      .write(true)
      .create_new(true)
      .open(partial)?;
    let mut writer = OriginalWriter::new(layout.codec(), layout.original_len(), file)
      .map_err(|e| unavailable(e.to_string()))?;
    let mut decoder = GroupDecoder::new(layout.params());
    let reading = Reading::new(self, purpose);
    let ahead = self.config().read_ahead()? / layout.shape().group_size().max(1);
    let ahead = ahead.clamp(1, MOST_GROUPS) as usize;
    let running = self
      .transfers
      .begin(layout.content_id(), Flow::Reading, layout.group_count());
    let mut fetched = FuturesOrdered::new();
    let mut groups = 0..layout.group_count();
    let mut bytes = Vec::new();
    for group in 0..layout.group_count() {
      while fetched.len() < ahead
        && let Some(next) = groups.next()
      {
        let shards = self.group_shards(found, next, &reading);
        fetched.push_back(Box::pin(shards) as Boxed<'_, Result<GroupShards, NodeError>>);
      }
      let Some(shards) = fetched.next().await else {
        break;
      };
      let (shards, from) = shards?;
      progress.add(&from);
      let length = layout.group_len(group).unwrap_or_default();
      if let ReadFor::Keeping(pace) = purpose {
        pace.spend(length).await;
      }
      bytes.clear();
      decoder
        .decode(&shards, length, &mut bytes)
        .map_err(|e| unavailable(e.to_string()))?;
      writer.write_all(&bytes)?;
      running.done(group);
      if let Some(shared) = shared {
        let _ = shared.keep_group(found.catalog, layout, group, &shards, &bytes);
      }
    }
    let decoded = writer.finish().map_err(|e| unavailable(e.to_string()))?;
    if decoded.content_id != layout.content_id() {
      return Err(unavailable("the rebuilt file does not match its ContentID"));
    }
    Ok(progress)
  }

  /// The bytes of `group` of a file's stored stream, from shards checked
  /// against the layout record.
  pub(crate) async fn stored_group(
    &self,
    found: &FoundFile,
    group: usize,
  ) -> Result<Vec<u8>, NodeError> {
    let reading = Reading::new(self, ReadFor::Reader);
    let (shards, _) = self.group_shards(found, group, &reading).await?;
    let length = found.layout.group_len(group).unwrap_or_default();
    let mut bytes = Vec::with_capacity(length as usize);
    GroupDecoder::new(found.layout.params())
      .decode(&shards, length, &mut bytes)
      .map_err(|e| unavailable(e.to_string()))?;
    Ok(bytes)
  }

  /// At least as many shards of `group` as its data shard count, from the
  /// store, then from holders, then from the file's sources. Holders say what
  /// they hold and send shards side by side, so one that does not answer
  /// holds up none of the others.
  async fn group_shards(
    &self,
    file: &FoundFile,
    group: usize,
    reading: &Reading<'_>,
  ) -> Result<GroupShards, NodeError> {
    let layout = &file.layout;
    let params = layout.params();
    let content = layout.content_id();
    let group_len = layout.group_len(group).unwrap_or_default();
    let shard_len = shard_size(group_len, params) as u64;
    let mut progress = Progress::default();
    let mut deadline = self
      .config()
      .reader_patience(file.catalog, group_len)?
      .map(|patience| Instant::now() + patience);
    let mut shards: Vec<Option<Vec<u8>>> = vec![None; params.total()];
    let mut found = 0;
    let id = |index: usize| ShardId {
      content_id: content,
      group: group as u32,
      index: index as u16,
    };
    for (index, slot) in shards.iter_mut().enumerate() {
      if found == params.data() {
        break;
      }
      let kept = self.store.get_shard(id(index)).ok().flatten();
      if let Some(bytes) = kept.or_else(|| self.read_shard(id(index))) {
        *slot = Some(bytes);
        found += 1;
        progress.report.from_store += 1;
      }
    }
    if found == params.data() {
      return Ok((shards, progress));
    }
    let peers = &reading.peers;
    let mut asked = FuturesUnordered::new();
    for &key in &file.holders.keys[1..] {
      asked.push(Box::pin(async move {
        let held = peers.held(key, content).await;
        (key, held.map(|held| of_group(&held, group)))
      }) as Boxed<'_, (Key, Option<BTreeSet<usize>>)>);
    }
    let mut offers = Offers::default();
    let mut sending = FuturesUnordered::new();
    let mut sources_tried = false;
    let mut tried_again = false;
    while found < params.data() {
      while found + offers.sending.len() < params.data()
        && let Some((key, index)) = offers.next(&shards)
        && let Some(hash) = layout.shard_hash(group, index)
      {
        sending.push(Box::pin(async move {
          let bytes = peers.shard_before(key, id(index), hash, shard_len, deadline);
          (key, index, bytes.await)
        }) as Boxed<'_, (Key, usize, Option<Vec<u8>>)>);
      }
      let mut late = false;
      // Patience is for answers on their way. Once every holder has answered,
      // the group is read from sources at once.
      let waiting = !asked.is_empty() || !sending.is_empty();
      tokio::select! {
        Some((key, held)) = asked.next(), if !asked.is_empty() => {
          offers.claims.extend(held.map(|held| (key, held)));
        }
        Some((key, index, bytes)) = sending.next(), if !sending.is_empty() => {
          offers.sent(key, index, bytes.is_some());
          if bytes.is_some() {
            shards[index] = bytes;
            found += 1;
            progress.report.from_holders += 1;
          }
        }
        () = passed(deadline), if waiting && deadline.is_some() => late = true,
        else => {
          if !sources_tried {
            late = true;
          } else if !tried_again && offers.has_failed() {
            // A holder that stalled may deliver when it is asked once more.
            tried_again = true;
            offers.failed.clear();
          } else {
            return Err(too_few(group));
          }
        }
      }
      if late {
        deadline = None;
        sources_tried = true;
        let _turn = reading.sources.lock().await;
        let (catalog, record) = (file.catalog, &file.record);
        let rebuilt = self
          .group_from_sources(catalog, record, layout, group, reading.purpose.purpose())
          .await;
        if let Ok(rebuilt) = rebuilt {
          return Ok((progress.take(rebuilt, group_len), progress));
        }
      }
    }
    Ok((shards, progress))
  }

  /// Every shard of a group, from the first external source of `record`
  /// that `catalog` uses for `purpose` and that returns bytes matching the
  /// layout. Sources are tried in `sources.order`, each paced to its
  /// `sources.<name>.rate`.
  pub(super) async fn group_from_sources(
    &self,
    catalog: CatalogId,
    record: &Record,
    layout: &LayoutRecord,
    group: usize,
    purpose: SourcePurpose,
  ) -> Result<FromSource, NodeError> {
    let order = self.config().source_order(catalog)?;
    let sources = self.sources();
    let mut candidates: Vec<_> = record
      .sources
      .iter()
      .filter_map(|reference| {
        sources
          .list
          .iter()
          .find(|s| s.schemes().contains(&reference.scheme.as_str()))
          .map(|source| (source, reference))
      })
      .collect();
    // A stable sort keeps the record's order among sources `order` leaves out.
    candidates.sort_by_key(|(source, _)| {
      order
        .iter()
        .position(|name| name == source.name())
        .unwrap_or(order.len())
    });
    for (source, reference) in candidates {
      let scope = Scope::File(Some(catalog), record.content_id);
      if !self.config().source_used(source.name(), scope, purpose)? {
        continue;
      }
      let name = source.name().to_string();
      let pair = (name.clone(), reference.id.clone());
      let flagged = lock(&self.bad_sources).get(&pair).copied();
      if flagged.is_some_and(|at| now() < at + LOST_FOR) {
        continue;
      }
      let rate = self.config().source_rate(source.name(), catalog)?;
      if rate > 0 {
        let bytes = layout.group_len(group).unwrap_or(0);
        let start = {
          let mut next = lock(&self.source_pace);
          let free = next
            .entry(source.name().to_string())
            .or_insert_with(Instant::now);
          let start = (*free).max(Instant::now());
          *free = start + std::time::Duration::from_secs_f64(bytes as f64 / rate as f64);
          start
        };
        tokio::time::sleep_until(start.into()).await;
      }
      let asked = Instant::now();
      if let Some(infohash) = (reference.scheme == "btih")
        .then(|| infohash_of(&reference.id))
        .flatten()
      {
        self.transfers.names_torrent(infohash, record.content_id);
      }
      let (source, identifier, layout) = (Arc::clone(source), reference.id.clone(), layout.clone());
      let group_len = layout.group_len(group);
      let scratch = self.folder.join("tmp");
      let fetched = tokio::task::spawn_blocking(move || {
        kimquy_sources::group_shards(source.as_ref(), &identifier, &layout, group, &scratch)
      })
      .await
      .map_err(|e| unavailable(e.to_string()))?;
      // A source that fails is skipped for the next one; one that sends
      // other bytes is also skipped for this identifier for a while.
      match fetched {
        Ok(shards) => {
          let flow = match purpose {
            SourcePurpose::Reading => Flow::Reading,
            SourcePurpose::Healing => Flow::Holding,
          };
          let bytes = group_len.unwrap_or_default();
          self
            .transfers
            .sourced(record.content_id, flow, &name, bytes, asked);
          return Ok(FromSource { name, shards });
        }
        Err(SourceError::Mismatch) => {
          lock(&self.bad_sources).insert(pair, now());
        }
        Err(_) => {}
      }
    }
    Err(too_few(group))
  }
}

type Key = [u8; 32];

/// What holders offer of a group, and what became of it.
#[derive(Default)]
struct Offers {
  claims: Vec<(Key, BTreeSet<usize>)>,
  /// The shards on their way, with their holders.
  sending: HashMap<usize, Key>,
  /// What holders did not deliver.
  failed: HashSet<(Key, usize)>,
}

impl Offers {
  /// The next shard to ask for, data shards first, since they need no
  /// decoding, from the holder that sends the fewest at the moment.
  fn next(&mut self, shards: &[Option<Vec<u8>>]) -> Option<(Key, usize)> {
    let sends = |key: &Key| {
      self
        .sending
        .values()
        .filter(|sender| *sender == key)
        .count()
    };
    let missing = (0..shards.len())
      .filter(|index| shards[*index].is_none() && !self.sending.contains_key(index));
    let next = missing.into_iter().find_map(|index| {
      let holders = self
        .claims
        .iter()
        .filter(|(key, held)| held.contains(&index) && !self.failed.contains(&(*key, index)));
      let (key, _) = holders.min_by_key(|(key, _)| sends(key))?;
      Some((*key, index))
    });
    if let Some((key, index)) = next {
      self.sending.insert(index, key);
    }
    next
  }

  fn sent(&mut self, key: Key, index: usize, delivered: bool) {
    self.sending.remove(&index);
    if !delivered {
      self.failed.insert((key, index));
    }
  }

  fn has_failed(&self) -> bool {
    !self.failed.is_empty()
  }
}

fn too_few(group: usize) -> NodeError {
  unavailable(format!(
    "too few shards of group {group} on holders, and no source of the file answered"
  ))
}

/// Completes once `deadline` has passed; never without one.
async fn passed(deadline: Option<Instant>) {
  match deadline {
    Some(deadline) => tokio::time::sleep_until(deadline.into()).await,
    None => std::future::pending().await,
  }
}
