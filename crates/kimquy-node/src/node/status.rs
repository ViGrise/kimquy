//! What a node knows about a catalog's durability: its holders and the
//! files whose groups have fewer live shards than their target.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use kimquy_catalog::{CatalogId, Record};
use kimquy_content::ContentId;
use kimquy_erasure::HeldShards;
use kimquy_replicate::healing::live;

use super::Node;
use super::replicate::{Peers, of_group};
use crate::NodeError;
use crate::locate::Location;
use crate::lock;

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
  /// Files whose layout record no holder had.
  pub unknown: u64,
  /// Files with a group below target.
  pub below_target: u64,
  /// Files with a group below its data shard count, which only an external
  /// source can rebuild.
  pub needs_source: u64,
  /// Files with a group below target, at most [`MAX_LISTED`].
  pub listed: Vec<FileStatus>,
  /// The file with the fewest live shards in a group, whether or not that
  /// is below its target.
  pub weakest: Option<FileStatus>,
}

impl Node {
  /// The holders of `catalog` and the files whose groups have fewer live
  /// shards than their target. Asks every holder which shards of each file
  /// it holds, so it costs one request per holder and file.
  pub async fn status(&self, catalog: CatalogId) -> Result<CatalogStatus, NodeError> {
    let (verified, view) = self
      .catalogs
      .view::<Record>(&catalog)?
      .ok_or_else(|| NodeError::Unavailable(format!("this node keeps no catalog {catalog}")))?;
    let space = self.space(catalog)?;
    let holders = self
      .holders(catalog, space, &verified.header.defaults)
      .await;
    let records = self.network.dht().holders(catalog.0).await;
    let peers = Peers::new(self);
    let counted: Vec<bool> = {
      let standing = lock(&self.standing);
      std::iter::once(true)
        .chain(holders.keys[1..].iter().map(|key| standing.proven(key)))
        .collect()
    };
    let mut status = CatalogStatus::default();
    for (_, visible) in view.iter() {
      let record = &visible.entry;
      status.files += 1;
      let Some(layout) = self.layout(&peers, &holders, record).await? else {
        status.unknown += 1;
        continue;
      };
      let content = record.content_id;
      let params = layout.params();
      let mut claims_by_holder = vec![self.own_claims(content)?.map(Arc::new)];
      for &key in &holders.keys[1..] {
        claims_by_holder.push(peers.held(key, content).await);
      }
      peers.forget_claims(&content);
      let threshold = holders.threshold(&layout, record);
      status.shards_per_group = status.shards_per_group.max(params.total() as u32);
      let mut file = FileStatus {
        content,
        path: record.path.clone(),
        below_target: 0,
        fewest_live: u32::MAX,
        target: 0,
        data: params.data() as u32,
      };
      for group in 0..layout.group_count() {
        let claims: Vec<Option<BTreeSet<usize>>> = claims_by_holder
          .iter()
          .map(|pairs| pairs.as_ref().map(|pairs| of_group(pairs, group)))
          .collect();
        let alive = live(&claims, &counted).len() as u32;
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
      if status
        .weakest
        .as_ref()
        .is_none_or(|weakest| file.fewest_live < weakest.fewest_live)
      {
        status.weakest = Some(file.clone());
      }
      if file.below_target > 0 {
        status.below_target += 1;
        if file.fewest_live < file.data {
          status.needs_source += 1;
        }
        if status.listed.len() < MAX_LISTED {
          status.listed.push(file);
        }
      }
    }
    status.holders = self.holder_statuses(&holders, records, &peers, &counted);
    Ok(status)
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
    holders: &super::replicate::Holders,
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
        });
      }
    }
    statuses
  }
}
