//! What a node knows about a catalog's durability: its holders and the
//! files whose groups have fewer live shards than their target.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kimquy_catalog::{CatalogId, MergedView, Record};
use kimquy_content::ContentId;
use kimquy_erasure::HeldShards;
use kimquy_net::Route;
use kimquy_replicate::healing::live;
use n0_future::{FuturesUnordered, StreamExt, join_all};

use super::Node;
use super::replicate::{Holders, Peers, of_group};
use super::survey::{Checked, CheckedShards, Survey};
use crate::NodeError;
use crate::locate::Location;
use crate::lock;

/// How long a status goes on asking holders about files. A catalog it does
/// not get through is told as far as it was checked.
const STATUS_TIME: Duration = Duration::from_secs(15);

/// How long the node checks files with one view of a catalog and its
/// holders.
const VIEW_TIME: Duration = Duration::from_secs(10 * 60);

/// How often the node looks for a survey to finish.
const FINISH_EVERY: Duration = Duration::from_secs(30);
/// How long what a survey found counts for an alert. Checking a large catalog
/// takes many hours, so it is longer than the day between two alerts.
const SURVEY_LASTS: Duration = Duration::from_secs(3 * 24 * 60 * 60);

/// Files whose holders are asked at a time. Each holder gets one request
/// per file.
const FILES_AT_ONCE: usize = 8;

/// The most files below target a status lists; the rest are counted.
pub const MAX_LISTED: usize = 1000;

/// A holder's standing with this node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HolderStanding {
  /// It passed an audit of this node, so its shards count as live.
  Proven,
  /// It has not passed an audit of this node yet.
  Unproven,
  /// It failed audits and is out of placement for a while.
  Lost,
}

/// One holder of a catalog, as this node sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HolderStatus {
  /// The holder's public key.
  pub public_key: [u8; 32],
  /// Bytes it gives the catalog.
  pub capacity: u64,
  /// Where its holder record says it is.
  pub declared: Location,
  /// Where this node counts it, after checking the declaration.
  pub counted: Location,
  /// Its standing with this node.
  pub standing: HolderStanding,
  /// Since when it has passed this node's audits without losing standing,
  /// in seconds since the Unix epoch.
  pub proven_since: Option<u64>,
  /// Since when a node in `reputation.trusted` says it has passed its audits.
  pub trusted_since: Option<u64>,
  /// Whether it answered this status round; this node always does.
  pub answered: bool,
  /// How this node's connection reaches it, while there is one.
  pub route: Option<Route>,
}

/// A file with groups below their target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileStatus {
  /// The file.
  pub content: ContentId,
  /// Its path in the catalog.
  pub path: String,
  /// Groups whose live shards are below the target.
  pub below_target: u32,
  /// The fewest live shards of any of its groups.
  pub fewest_live: u32,
  /// The live shards a group should keep: the healing threshold, or every
  /// placed shard when the catalog has fewer holders than that.
  pub target: u32,
  /// The data shard count: a group with fewer live shards needs a source.
  pub data: u32,
}

impl FileStatus {
  /// Shards its weakest group can lose and still be rebuilt from the
  /// others; negative when it needs a source.
  pub fn spare(&self) -> i64 {
    i64::from(self.fewest_live) - i64::from(self.data)
  }

  /// Whether its weakest group has less than a quarter of the spare shards
  /// it should have.
  fn is_critical(&self) -> bool {
    self.spare() < 0 || self.spare() * 4 < i64::from(self.target) - i64::from(self.data)
  }
}

/// Files, and their size.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Files {
  /// How many.
  pub count: u64,
  /// Bytes of their originals.
  pub bytes: u64,
}

impl Files {
  pub(super) fn add(&mut self, bytes: u64) {
    self.count += 1;
    self.bytes += bytes;
  }
}

/// The files checked, by how many live shards their weakest group has.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Spread {
  /// As many as it should keep.
  pub enough: Files,
  /// Fewer.
  pub below: Files,
  /// Less than a quarter of the spare shards it should have. This includes
  /// files with as many as the holders of a small catalog can keep, such as
  /// those only their publisher holds.
  pub critical: Files,
  /// Fewer than its data shard count and than it should keep, so only an
  /// external source or a holder that returns brings it back.
  pub lost: Files,
  /// Not known, because no holder had the layout record.
  pub unknown: Files,
}

impl Spread {
  /// The files that are like `file`.
  pub(super) fn of(&mut self, file: &FileStatus) -> &mut Files {
    if file.below_target > 0 && file.spare() < 0 {
      &mut self.lost
    } else if file.is_critical() {
      &mut self.critical
    } else if file.below_target == 0 {
      &mut self.enough
    } else {
      &mut self.below
    }
  }

  pub(super) fn merge(&mut self, other: &Self) {
    for (sum, more) in [
      (&mut self.enough, other.enough),
      (&mut self.below, other.below),
      (&mut self.critical, other.critical),
      (&mut self.lost, other.lost),
      (&mut self.unknown, other.unknown),
    ] {
      sum.count += more.count;
      sum.bytes += more.bytes;
    }
  }
}

/// A catalog's holders and durability, as this node sees them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CatalogStatus {
  /// This node, then every holder with a current record.
  pub holders: Vec<HolderStatus>,
  /// Files the catalog lists.
  pub files: u64,
  /// The most shards a group of any file has: the holders the catalog needs
  /// to keep every shard of a group on a different node.
  pub shards_per_group: u32,
  /// The files checked so far, which are a random sample of a catalog that
  /// was not checked whole.
  pub spread: Spread,
  /// Files with a group below target.
  pub below_target: u64,
  /// Files with a group below target, the weakest first, at most
  /// [`MAX_LISTED`].
  pub listed: Vec<FileStatus>,
  /// The file whose weakest group can lose the fewest shards, whether or
  /// not that is below its target.
  pub weakest: Option<FileStatus>,
}

impl CatalogStatus {
  /// Files checked so far; all of them once this is [`CatalogStatus::files`].
  pub fn checked(&self) -> u64 {
    let Spread {
      enough,
      below,
      critical,
      lost,
      unknown,
    } = self.spread;
    let checked = enough.count + below.count + critical.count + lost.count + unknown.count;
    // Files may have left the catalog since they were checked.
    checked.min(self.files)
  }

  /// Files with a group below its data shard count, which only an external
  /// source can rebuild.
  pub fn needs_source(&self) -> u64 {
    self.spread.lost.count
  }
}

/// The survey of a catalog. Whoever checks files holds it for a batch at a
/// time.
pub(super) type SharedSurvey = Arc<tokio::sync::Mutex<Survey>>;

/// What checking the files of a catalog takes.
struct Checking<'a> {
  view: &'a MergedView<Record>,
  holders: &'a Holders,
  peers: Peers<'a>,
  /// Whether each holder's claims count toward live shards.
  counted: Vec<bool>,
}

impl Node {
  /// The holders of `catalog` and the files whose groups have fewer live
  /// shards than their target. Asks every holder which shards of each file
  /// it holds, for [`STATUS_TIME`]: a large catalog is told as far as it was
  /// checked, by this call and those before it. A node that runs checks the
  /// rest in the background.
  pub async fn status(&self, catalog: CatalogId) -> Result<CatalogStatus, NodeError> {
    self.survey(catalog, STATUS_TIME, true).await
  }

  /// Checks files of `catalog` for `time`: those never checked, then with
  /// `again` set every other one, too.
  async fn survey(
    &self,
    catalog: CatalogId,
    time: Duration,
    again: bool,
  ) -> Result<CatalogStatus, NodeError> {
    let began = Instant::now();
    let (verified, view) = self
      .catalogs
      .view::<Record>(&catalog)?
      .ok_or_else(|| NodeError::Unavailable(format!("this node keeps no catalog {catalog}")))?;
    let space = self.space(catalog)?;
    let holders = self
      .holders(catalog, space, &verified.header.defaults)
      .await;
    let records = self.network.dht().holders(catalog.0).await;
    let counted: Vec<bool> = {
      let standing = lock(&self.standing);
      std::iter::once(true)
        .chain((1..holders.keys.len()).map(|index| holders.counts(index, &standing)))
        .collect()
    };
    let checking = Checking {
      view: &view,
      holders: &holders,
      peers: Peers::new(self),
      counted,
    };
    let contents: Vec<ContentId> = view.iter().map(|(key, _)| ContentId(*key)).collect();
    let survey = Arc::clone(lock(&self.surveys).entry(catalog).or_default());
    let mut status = loop {
      let mut survey = survey.lock().await;
      let batch = survey.next(&contents, again.then_some(began));
      if batch.is_empty() || began.elapsed() >= time {
        break survey.status(contents.len() as u64);
      }
      let mut waiting = batch.iter().flat_map(|(_, range)| &contents[range.clone()]);
      let mut asking = FuturesUnordered::new();
      let mut checked = Vec::new();
      loop {
        while asking.len() < FILES_AT_ONCE
          && let Some(content) = waiting.next()
        {
          asking.push(self.check(&checking, *content));
        }
        match asking.next().await {
          Some(file) => checked.extend(file?),
          None => break,
        }
      }
      survey.take(batch.into_iter().map(|(part, _)| part), checked);
    };
    status.holders = self.holder_statuses(&holders, records, &checking.peers, &checking.counted);
    Ok(status)
  }

  /// Drops what a survey of `catalog` found more than [`SURVEY_LASTS`] ago,
  /// so the background task checks those files again before anyone judges.
  pub(super) async fn forget_old_surveys(&self, catalog: CatalogId) {
    let survey = Arc::clone(lock(&self.surveys).entry(catalog).or_default());
    if let Some(oldest) = Instant::now().checked_sub(SURVEY_LASTS) {
      survey.lock().await.forget_before(oldest);
    }
  }

  /// Checks the files that a status began with and did not get to, so a
  /// large catalog that someone asks about is known whole after a while.
  pub(super) async fn finish_surveys(self: Arc<Self>) {
    loop {
      tokio::time::sleep(FINISH_EVERY).await;
      let surveys: Vec<(CatalogId, SharedSurvey)> = lock(&self.surveys)
        .iter()
        .map(|(catalog, survey)| (*catalog, Arc::clone(survey)))
        .collect();
      for (catalog, survey) in surveys {
        while !survey.lock().await.is_complete() {
          // A catalog that cannot be read is tried again later.
          if self.survey(catalog, VIEW_TIME, false).await.is_err() {
            break;
          }
        }
      }
    }
  }

  /// Asks every holder what it holds of the file `content`.
  async fn check(
    &self,
    checking: &Checking<'_>,
    content: ContentId,
  ) -> Result<Option<Checked>, NodeError> {
    let (holders, peers) = (checking.holders, &checking.peers);
    let Some(visible) = checking.view.get(&content.0) else {
      return Ok(None);
    };
    let record = &visible.entry;
    let size = record.size;
    let Some(layout) = self.layout(peers, holders, record).await? else {
      return Ok(Some(Checked {
        content,
        size,
        found: None,
      }));
    };
    let params = layout.params();
    let mut claims_by_holder = vec![self.own_claims(content)?.map(Arc::new)];
    let others = holders.keys[1..].iter();
    claims_by_holder.extend(join_all(others.map(|&key| peers.held(key, content))).await);
    peers.forget_claims(&content);
    let threshold = holders.threshold(&layout, record);
    let mut file = FileStatus {
      content,
      path: record.path.clone(),
      below_target: 0,
      fewest_live: params.total() as u32,
      target: 0,
      data: params.data() as u32,
    };
    for group in 0..layout.group_count() {
      let claims: Vec<Option<BTreeSet<usize>>> = claims_by_holder
        .iter()
        .map(|pairs| pairs.as_ref().map(|pairs| of_group(pairs, group)))
        .collect();
      let alive = live(&claims, &checking.counted).len() as u32;
      // A group that reaches the threshold is healthy wherever its shards
      // are placed, so a healthy file costs one placement.
      let target = if group == 0 || (alive as usize) < threshold {
        let placed = holders.place(&content, group, params.total());
        threshold.min(placed.iter().flatten().count()) as u32
      } else {
        0
      };
      file.target = file.target.max(target);
      file.fewest_live = file.fewest_live.min(alive);
      if alive < target {
        file.below_target += 1;
      }
    }
    Ok(Some(Checked {
      content,
      size,
      found: Some(CheckedShards {
        status: file,
        shards_per_group: params.total() as u32,
      }),
    }))
  }

  /// The shards of `content` this node holds.
  fn own_claims(&self, content: ContentId) -> Result<Option<HeldShards>, NodeError> {
    let store_error = |e: kimquy_store::StoreError| NodeError::Unavailable(e.to_string());
    let mut held = self.store.held(content, 0).map_err(store_error)?;
    while let Some(next) = held.next() {
      held.append(self.store.held(content, next).map_err(store_error)?);
    }
    Ok(Some(held))
  }

  fn holder_statuses(
    &self,
    holders: &Holders,
    records: Vec<kimquy_net::dht::HolderRecord>,
    peers: &Peers<'_>,
    counted: &[bool],
  ) -> Vec<HolderStatus> {
    let declared: HashMap<[u8; 32], (u64, Location)> = records
      .into_iter()
      .map(|r| {
        let location = Location {
          country: r.country,
          network: r.network,
        };
        (r.public_key, (r.capacity, location))
      })
      .collect();
    let mut statuses = Vec::new();
    for (index, key) in holders.keys.iter().enumerate() {
      let Some(entry) = holders.entry(index) else {
        continue;
      };
      let counted_at = Location {
        country: entry.country.clone(),
        network: entry.network.clone(),
      };
      statuses.push(HolderStatus {
        public_key: *key,
        capacity: entry.capacity,
        declared: declared
          .get(key)
          .map_or_else(|| counted_at.clone(), |(_, l)| l.clone()),
        counted: counted_at,
        standing: if counted.get(index).copied().unwrap_or(false) {
          HolderStanding::Proven
        } else {
          HolderStanding::Unproven
        },
        answered: index == 0 || peers.reached(key) == Some(true),
        proven_since: (index > 0)
          .then(|| crate::lock(&self.standing).proven_since(key))
          .flatten(),
        trusted_since: self.trusted.since(key),
        route: peers.route(key),
      });
    }
    for (key, (capacity, location)) in declared {
      if !holders.keys.contains(&key) {
        statuses.push(HolderStatus {
          public_key: key,
          capacity,
          declared: location,
          counted: Location::default(),
          standing: HolderStanding::Lost,
          answered: false,
          proven_since: None,
          trusted_since: self.trusted.since(&key),
          route: None,
        });
      }
    }
    statuses
  }
}
