//! Reading a file from the network: shards from the store, then from the
//! catalog's holders, then from external sources, rebuilt and checked
//! against the ContentID. A group that holders do not deliver within the
//! reader's patience (`sources.reader_wait`, `sources.reader_min_rate`) is
//! read from sources, and from holders again when no source answers.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use kimquy_catalog::{CatalogId, CatalogKind, Record};
use kimquy_content::{ContentId, OriginalWriter};
use kimquy_erasure::{GroupDecoder, LayoutRecord, ShardId};
use kimquy_replicate::standing::LOST_FOR;
use kimquy_sources::SourceError;

use super::reads::SharedReads;
use super::replicate::{Holders, Peers};
use super::{Node, now};
use crate::Scope;
use crate::config::SourcePurpose;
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
}

/// A file a catalog lists, with what reading its groups takes.
pub(crate) struct FoundFile {
  catalog: CatalogId,
  record: Record,
  pub(crate) layout: Arc<LayoutRecord>,
  holders: Holders,
}

/// The group a reader may read from sources when holders are too slow.
struct Late<'a> {
  catalog: CatalogId,
  record: &'a Record,
  layout: &'a LayoutRecord,
  group: usize,
}

fn unavailable(message: impl Into<String>) -> NodeError {
  NodeError::Unavailable(message.into())
}

impl Node {
  /// The catalog that lists `content`, and its record, among the catalogs
  /// the node keeps; a tombstoned file is listed by none.
  fn find(&self, content: ContentId) -> Result<Option<(CatalogId, Record)>, NodeError> {
    for catalog in self.catalogs.known()? {
      let Some(head) = self.catalogs.head(&catalog)? else {
        continue;
      };
      if head.verify()?.0.header.kind != CatalogKind::Content {
        continue;
      }
      if let Ok(Some((_, view))) = self.catalogs.view::<Record>(&catalog)
        && let Some(visible) = view.get(&content.0)
      {
        return Ok(Some((catalog, visible.entry.clone())));
      }
    }
    Ok(None)
  }

  /// Writes the file `content` to `out`, a path that must not exist. Every
  /// shard is checked against the layout record and the whole file against
  /// the ContentID before `out` appears. The node shares what it read where
  /// `sharing.reads` is on.
  pub async fn read(&self, content: ContentId, out: &Path) -> Result<ReadReport, NodeError> {
    self.read_file(content, out, true).await
  }

  /// [`Node::read`], sharing what was read when `share` is set.
  pub(super) async fn read_file(
    &self,
    content: ContentId,
    out: &Path,
    share: bool,
  ) -> Result<ReadReport, NodeError> {
    if out.exists() {
      return Err(unavailable(format!("{} already exists", out.display())));
    }
    self.check_blocklist(&content)?;
    let (catalog, record) = self
      .find(content)?
      .ok_or_else(|| unavailable(format!("no catalog this node keeps lists {content}")))?;
    let file = self.locate(catalog, record).await?;
    let partial = PathBuf::from(format!("{}.kimquy-part", out.display()));
    let shared = if share {
      self
        .sharing(file.catalog, &file.record)?
        .filter(|shared| shared.begin(file.catalog, &file.layout))
    } else {
      None
    };
    let read = self.read_into(&file, &partial, shared).await;
    if let Some(shared) = shared {
      let taken = read.as_ref().map_or(0, |progress| progress.from_swarm);
      // The reader has its file whether or not the node can share it.
      let _ = shared.finish(file.catalog, &file.layout, read.is_ok(), taken);
    }
    match read.map(|progress| progress.report) {
      Ok(report) => {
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
    let mut peers = Peers::new(self);
    let layout = self
      .layout(&mut peers, &holders, &record)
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
  ) -> Result<Progress, NodeError> {
    let mut progress = Progress::default();
    let layout = &found.layout;
    let file = fs::OpenOptions::new()
      .write(true)
      .create_new(true)
      .open(partial)?;
    let mut writer =
      OriginalWriter::new(layout.codec(), file).map_err(|e| unavailable(e.to_string()))?;
    let mut decoder = GroupDecoder::new(layout.params());
    let mut peers = Peers::new(self);
    let mut bytes = Vec::new();
    for group in 0..layout.group_count() {
      let shards = self
        .group_shards(found, group, &mut peers, &mut progress)
        .await?;
      let length = layout.group_len(group).unwrap_or_default();
      bytes.clear();
      decoder
        .decode(&shards, length, &mut bytes)
        .map_err(|e| unavailable(e.to_string()))?;
      writer.write_all(&bytes)?;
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
    let mut peers = Peers::new(self);
    let shards = self
      .group_shards(found, group, &mut peers, &mut Progress::default())
      .await?;
    let length = found.layout.group_len(group).unwrap_or_default();
    let mut bytes = Vec::with_capacity(length as usize);
    GroupDecoder::new(found.layout.params())
      .decode(&shards, length, &mut bytes)
      .map_err(|e| unavailable(e.to_string()))?;
    Ok(bytes)
  }

  /// At least as many shards of `group` as its data shard count, from the
  /// store, then from holders, then from the file's sources.
  async fn group_shards(
    &self,
    found_file: &FoundFile,
    group: usize,
    peers: &mut Peers<'_>,
    progress: &mut Progress,
  ) -> Result<Vec<Option<Vec<u8>>>, NodeError> {
    let FoundFile {
      catalog,
      record,
      layout,
      holders,
    } = found_file;
    let catalog = *catalog;
    let params = layout.params();
    let content = layout.content_id();
    let group_len = layout.group_len(group).unwrap_or_default();
    let mut deadline = self
      .config()
      .reader_patience(catalog, group_len)?
      .map(|patience| Instant::now() + patience);
    let mut sources_tried = false;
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
    'holders: for &key in &holders.keys[1..] {
      if found == params.data() {
        break;
      }
      let late = Late {
        catalog,
        record,
        layout,
        group,
      };
      if let Some(rebuilt) = self
        .when_late(&late, &mut deadline, &mut sources_tried)
        .await
      {
        shards = progress.take(rebuilt, group_len);
        found = params.data();
        break 'holders;
      }
      let claimed: Vec<usize> = match peers.held(key, content).await {
        Some(pairs) => pairs
          .iter()
          .filter(|&&(g, _)| g as usize == group)
          .map(|&(_, index)| usize::from(index))
          .collect(),
        None => continue,
      };
      for index in claimed {
        if found == params.data() {
          break;
        }
        let Some(hash) = layout.shard_hash(group, index) else {
          continue;
        };
        if let Some(rebuilt) = self
          .when_late(&late, &mut deadline, &mut sources_tried)
          .await
        {
          shards = progress.take(rebuilt, group_len);
          found = params.data();
          break 'holders;
        }
        if shards.get(index).is_some_and(Option::is_none)
          && let Some(bytes) = peers.shard_before(key, id(index), hash, deadline).await
        {
          shards[index] = Some(bytes);
          found += 1;
          progress.report.from_holders += 1;
        }
      }
    }
    if found < params.data() {
      if sources_tried {
        return Err(unavailable(format!(
          "too few shards of group {group} on holders, and no source of the file answered"
        )));
      }
      let rebuilt = self
        .group_from_sources(catalog, record, layout, group, SourcePurpose::Reading)
        .await?;
      shards = progress.take(rebuilt, group_len);
    }
    Ok(shards)
  }

  /// Every shard of the group in `late`, from its sources, once `deadline`
  /// has passed. Sources are tried once per group: `deadline` is cleared
  /// and `tried` set.
  async fn when_late(
    &self,
    late: &Late<'_>,
    deadline: &mut Option<Instant>,
    tried: &mut bool,
  ) -> Option<FromSource> {
    if deadline.is_none_or(|d| Instant::now() < d) {
      return None;
    }
    *deadline = None;
    *tried = true;
    self
      .group_from_sources(
        late.catalog,
        late.record,
        late.layout,
        late.group,
        SourcePurpose::Reading,
      )
      .await
      .ok()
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
      let (source, identifier, layout) = (Arc::clone(source), reference.id.clone(), layout.clone());
      let scratch = self.folder.join("tmp");
      let fetched = tokio::task::spawn_blocking(move || {
        kimquy_sources::group_shards(source.as_ref(), &identifier, &layout, group, &scratch)
      })
      .await
      .map_err(|e| unavailable(e.to_string()))?;
      // A source that fails is skipped for the next one; one that sends
      // other bytes is also skipped for this identifier for a while.
      match fetched {
        Ok(shards) => return Ok(FromSource { name, shards }),
        Err(SourceError::Mismatch) => {
          lock(&self.bad_sources).insert(pair, now());
        }
        Err(_) => {}
      }
    }
    Err(unavailable(format!(
      "too few shards of group {group} on holders, and no source of the file answered"
    )))
  }
}
