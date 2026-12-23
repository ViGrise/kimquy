//! Replication on a node: holding the shards placement assigns it,
//! rebuilding shards no holder has, handing over shards placement moved,
//! and auditing the other holders (`docs/replication.md`).

mod assigned;
mod audit;
mod group;
mod holders;
mod peers;

pub(in crate::node) use assigned::Assigned;
use assigned::Unsettled;
pub(in crate::node) use holders::Holders;
pub(in crate::node) use peers::{Peers, of_group};

use std::fs;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kimquy_catalog::{CatalogId, MergedView, Record};
use kimquy_erasure::LayoutRecord;
use kimquy_net::MAX_SMALL_OBJECT;
use kimquy_store::{Owner, StoreError};
use n0_future::{FuturesUnordered, StreamExt};
use tokio::sync::{OnceCell, Semaphore};

use crate::node::pace::Pace;
use crate::node::read::ReadFor;
use crate::node::{Flow, Node, lock};
use crate::{NodeError, Scope};
use group::{GroupRound, Space};

/// How long a holder may take to connect, say what it holds or answer an
/// audit.
/// It allows for one relay hop.
const PEER_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a holder may take to send a shard. One that keeps the whole file
/// may have to compress and encode the shard's group first.
const SHARD_TIMEOUT: Duration = Duration::from_secs(30);

/// Files, and groups to place, that a round takes at a time.
const BATCH_FILES: usize = 1024;
const BATCH_GROUPS: usize = 16 * 1024;

/// What one replication round did for a catalog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Replication {
  /// Shards fetched from another holder.
  pub fetched: usize,
  /// Shards rebuilt from other shards of their group.
  pub rebuilt: usize,
  /// Shards dropped after the holder placement assigns them proved it has them.
  pub handed_over: usize,
  /// Files released because the catalog no longer lists them.
  pub released: usize,
  /// Assigned shards that could be neither fetched nor rebuilt.
  pub missing: usize,
  /// Assigned shards left out because the catalog's quota is used up.
  pub over_quota: usize,
  /// Assigned shards rebuilt from an external source, because too few
  /// shards of their group were left on holders.
  pub from_sources: usize,
  /// Files kept whole because the catalog is pinned (`storage.pin = "full"`).
  pub pinned: usize,
  /// Assigned shards left for later: the group has enough live shards, or
  /// another holder rebuilds it.
  pub waiting: usize,
}

/// What one audit round found for a catalog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Audits {
  /// Holders whose audit passed.
  pub passed: usize,
  /// Holders whose audit failed.
  pub failed: usize,
  /// Holders that lost standing in this round.
  pub lost: usize,
}

fn store_error(e: StoreError) -> NodeError {
  NodeError::Unavailable(e.to_string())
}

impl Node {
  /// Reads `record`'s file from the network and keeps it whole for `owner`;
  /// the whole file replaces the shards of it the store held.
  async fn pin(
    &self,
    owner: Owner,
    record: &Record,
    layout: &LayoutRecord,
    pace: &Pace,
  ) -> Result<(), NodeError> {
    let scratch = self.folder.join("tmp");
    fs::create_dir_all(&scratch)?;
    let file = scratch.join(format!("pin-{}", record.content_id));
    let _ = fs::remove_file(&file);
    let result = async {
      let paced = ReadFor::Keeping(pace);
      self.read_file(record.content_id, &file, paced).await?;
      self.store.put_layout(layout).map_err(store_error)?;
      self
        .store
        .pin_whole_file(owner, record.content_id, &file, Path::new(&record.path))
        .map_err(store_error)?;
      Ok(())
    }
    .await;
    let _ = fs::remove_file(&file);
    result
  }

  /// Bytes the store keeps for `owner`: shards, and whole files at their
  /// original length when `counts_whole` is set.
  pub(super) fn used(&self, owner: Owner, counts_whole: bool) -> Result<u64, NodeError> {
    let mut used = 0;
    for content in self.store.owned_by(owner).map_err(store_error)? {
      let Some(shape) = self.store.shape(content).map_err(store_error)? else {
        continue;
      };
      if self
        .store
        .whole_file_path(content)
        .map_err(store_error)?
        .is_some()
      {
        if counts_whole {
          used += shape.original_len;
        }
        continue;
      }
      for id in self.store.shards_of(content).map_err(store_error)? {
        used += shape.shard_len(id.group as usize).unwrap_or(0);
      }
    }
    Ok(used)
  }

  /// The layout record of `record`'s file: from the store, memory or a
  /// holder, checked against the record. It grows with the file: 128 bytes
  /// for each MiB at the default coding and the smallest block. A holder that
  /// sends far more than any coding in use makes of it is cut off.
  pub(super) async fn layout(
    &self,
    peers: &Peers<'_>,
    holders: &Holders,
    record: &Record,
  ) -> Result<Option<Arc<LayoutRecord>>, NodeError> {
    if let Some(layout) = self.store.layout(record.content_id).map_err(store_error)? {
      return Ok(Some(layout));
    }
    if let Some(layout) = lock(&self.layouts).get(&record.layout_id) {
      return Ok(Some(layout));
    }
    for &key in &holders.keys[1..] {
      let Some(peer) = peers.get(key).await else {
        continue;
      };
      let most = MAX_SMALL_OBJECT + record.size / 1024;
      let fetched = peer
        .object_within(&record.layout_id.0, most, Some(PEER_TIMEOUT))
        .await;
      let bytes = match fetched {
        Ok(Some(bytes)) => bytes,
        Err(kimquy_net::NetError::HashMismatch) => {
          peers.misbehaved(key);
          continue;
        }
        _ => continue,
      };
      let Ok(layout) = LayoutRecord::decode(&bytes) else {
        continue;
      };
      let of_record = layout.content_id() == record.content_id
        && layout.original_len() == record.size
        && layout.id().ok() == Some(record.layout_id);
      if of_record {
        let layout = Arc::new(layout);
        lock(&self.layouts).insert(record.layout_id, Arc::clone(&layout));
        return Ok(Some(layout));
      }
    }
    Ok(None)
  }

  /// One replication round for `catalog` with `quota` bytes: releases files
  /// the catalog no longer lists (runtime invariant 4), then, for every file with
  /// a license `licenses.allow` accepts (runtime invariant 3), fetches or
  /// rebuilds the shards placement assigns this node and hands over the
  /// ones it assigns elsewhere. Groups whose assigned shard the store holds,
  /// and no other, need nothing. `assigned` holds the assignments of the
  /// round before.
  async fn replicate(
    &self,
    catalog: CatalogId,
    quota: u64,
    view: &MergedView<Record>,
    holders: &Holders,
    assigned: &mut Assigned,
  ) -> Result<Replication, NodeError> {
    let mut report = Replication::default();
    let owner = Owner(catalog.0);
    let mut unlisted = false;
    for content in self.store.owned_by(owner).map_err(store_error)? {
      if self.blocklist.contains(&content) {
        self.store.release(owner, content).map_err(store_error)?;
        report.released += 1;
      } else if view.get(&content.0).is_none() {
        unlisted = true;
      }
    }
    if unlisted {
      // `view` may be older than a file published since.
      let publisher = self.publisher.clone();
      report.released += tokio::task::spawn_blocking(move || publisher.release_unlisted(catalog))
        .await
        .map_err(|e| NodeError::Unavailable(e.to_string()))??;
    }
    let counts_whole = !self.published()?.contains(&catalog)
      || self.config().enabled("storage.count_published", catalog)?;
    let transfers = self.config().healing_transfers(catalog)?;
    let round = CatalogRound {
      node: self,
      peers: Peers::sharing(self, transfers as u32, Flow::Holding),
      transfers,
      turns: Semaphore::new(transfers),
      rebuilding: tokio::sync::Mutex::new(()),
      holders,
      owner,
      space: Space::new(self.used(owner, counts_whole)?, quota),
      healing: self.config().enabled("healing.enabled", catalog)?,
      pace: Pace::new(self.config().healing_bandwidth(catalog)?),
      report: Mutex::new(report),
    };
    assigned.follow(holders.placed_by(), |content| {
      view.get(&content.0).is_some()
    });
    let threads = self.publisher.threads();
    let mut batch: Vec<&Record> = Vec::new();
    let (mut unplaced, mut groups) = (Vec::new(), 0);
    for (_, visible) in view.iter() {
      let record = &visible.entry;
      let content = record.content_id;
      let whole = self
        .store
        .whole_file_path(content)
        .map_err(store_error)?
        .is_some();
      if whole
        || !self.config().allows(catalog, &record.license)?
        || self.blocklist.contains(&content)
      {
        continue;
      }
      if self
        .config()
        .pins_whole_files(Scope::File(Some(catalog), content))?
      {
        round.pin(record).await?;
        continue;
      }
      if !assigned.knows(&content, &record.layout_id) {
        let Some(layout) = self.layout(&round.peers, holders, record).await? else {
          lock(&round.report).missing += 1;
          continue;
        };
        groups += layout.group_count();
        unplaced.push((content, record.layout_id, layout.shape()));
      }
      batch.push(record);
      if groups >= BATCH_GROUPS || batch.len() >= BATCH_FILES {
        groups = 0;
        let unplaced = std::mem::take(&mut unplaced);
        assigned
          .place(unplaced, &holders.placement, threads)
          .await?;
        round.files(&std::mem::take(&mut batch), assigned).await?;
      }
    }
    assigned
      .place(unplaced, &holders.placement, threads)
      .await?;
    round.files(&batch, assigned).await?;
    let report = lock(&round.report).clone();
    Ok(report)
  }

  /// One round of replication and audits for `catalog` with `quota` bytes,
  /// from one view of its holders. Replication runs when `replicate` is
  /// set; audits reach every holder when `every` is set.
  pub(crate) async fn maintain(
    &self,
    catalog: CatalogId,
    quota: u64,
    replicate: bool,
    every: bool,
  ) -> Result<(Replication, Audits), NodeError> {
    let Some((verified, view)) = self.accepted(catalog)? else {
      return Ok(Default::default());
    };
    let params = &verified.header.defaults;
    let space = self.space(catalog)?;
    let holders = self.holders(catalog, space, params).await;
    if space > 0 {
      lock(&self.rated).insert(catalog, holders.keys[1..].to_vec());
    } else {
      lock(&self.rated).remove(&catalog);
    }
    let replication = if replicate {
      // Taken for the round and put back after it; a round that fails, or
      // one that runs beside another, places the files again.
      let mut assigned = lock(&self.assigned).remove(&catalog).unwrap_or_default();
      let replication = self
        .replicate(catalog, quota, &view, &holders, &mut assigned)
        .await?;
      lock(&self.assigned).insert(catalog, assigned);
      replication
    } else {
      Replication::default()
    };
    let audits = if self.config().enabled("audits.enabled", catalog)? {
      self.audit(catalog, params, &view, &holders, every).await?
    } else {
      Audits::default()
    };
    Ok((replication, audits))
  }
}

/// The replication round of one catalog, which works on several groups side
/// by side.
struct CatalogRound<'a> {
  node: &'a Node,
  peers: Peers<'a>,
  holders: &'a Holders,
  owner: Owner,
  space: Space,
  /// `healing.enabled`: whether this node rebuilds groups.
  healing: bool,
  /// `healing.transfers`: groups worked on side by side.
  transfers: usize,
  turns: Semaphore,
  /// Held while a group is rebuilt.
  rebuilding: tokio::sync::Mutex<()>,
  /// `healing.bandwidth`, over the shards and source bytes fetched.
  pace: Pace,
  report: Mutex<Replication>,
}

/// A piece of a round's work.
type Work<'a> = Pin<Box<dyn Future<Output = Result<(), NodeError>> + Send + 'a>>;

impl CatalogRound<'_> {
  /// Keeps `record`'s file whole, as `storage.pin` asks.
  async fn pin(&self, record: &Record) -> Result<(), NodeError> {
    let layout = self.node.layout(&self.peers, self.holders, record).await?;
    let Some(layout) = layout else {
      lock(&self.report).missing += 1;
      return Ok(());
    };
    if !self.space.take(layout.original_len()) {
      lock(&self.report).over_quota += 1;
    } else if self
      .node
      .pin(self.owner, record, &layout, &self.pace)
      .await
      .is_ok()
    {
      lock(&self.report).pinned += 1;
    } else {
      self.space.give_back(layout.original_len());
      lock(&self.report).missing += 1;
    }
    Ok(())
  }

  /// Works on the groups of `records`' files whose shards in the store differ
  /// from the ones `assigned` to this node.
  async fn files(&self, records: &[&Record], assigned: &Assigned) -> Result<(), NodeError> {
    let mut records = records.iter();
    let next = || {
      let record = records.next()?;
      Some(Box::pin(self.file(record, assigned)) as Work<'_>)
    };
    self.side_by_side(next).await
  }

  async fn file(&self, record: &Record, assigned: &Assigned) -> Result<(), NodeError> {
    let content = record.content_id;
    let catalog = CatalogId(self.owner.0);
    // It may have been removed or blocked since the round began.
    if self.node.blocklist.contains(&content)
      || lock(&self.node.removed).contains(&(catalog, content))
    {
      return Ok(());
    }
    let held = self.node.store.shards_of(content).map_err(store_error)?;
    let layout = OnceCell::new();
    let to_do = assigned.unsettled(&content, &held).count();
    if to_do == 0 {
      return Ok(());
    }
    let running = &self.node.transfers.begin(content, Flow::Holding, to_do);
    let layout = &layout;
    let mut unsettled = assigned.unsettled(&content, &held).enumerate();
    let next = || {
      let (at, unsettled) = unsettled.next()?;
      let work = async move {
        self.group(record, layout, unsettled).await?;
        running.done(at);
        Ok(())
      };
      Some(Box::pin(work) as Work<'_>)
    };
    self.side_by_side(next).await?;
    self.peers.forget_claims(&content);
    Ok(())
  }

  /// Works on one group of `record`'s file, whose layout the first group that
  /// needs it finds for all.
  async fn group(
    &self,
    record: &Record,
    layout: &OnceCell<Option<Arc<LayoutRecord>>>,
    unsettled: Unsettled<'_>,
  ) -> Result<(), NodeError> {
    let _turn = self.turns.acquire().await;
    if unsettled.held.is_empty() && !self.space.fits(unsettled.shard_len) {
      lock(&self.report).over_quota += 1;
      return Ok(());
    }
    let fetch = || self.node.layout(&self.peers, self.holders, record);
    let Some(layout) = layout.get_or_try_init(fetch).await? else {
      lock(&self.report).missing += 1;
      return Ok(());
    };
    let group = GroupRound {
      round: self,
      layout,
      record,
      group: unsettled.group,
      held: unsettled.held,
    };
    group.run().await
  }

  /// Runs the pieces of work `next` gives, as many at once as the round may
  /// transfer shards, until all are done or one fails.
  async fn side_by_side<'w>(
    &self,
    mut next: impl FnMut() -> Option<Work<'w>>,
  ) -> Result<(), NodeError> {
    let mut running = FuturesUnordered::new();
    loop {
      while running.len() < self.transfers
        && let Some(work) = next()
      {
        running.push(work);
      }
      match running.next().await {
        Some(done) => done?,
        None => return Ok(()),
      }
    }
  }
}
