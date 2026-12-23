//! The holders placement uses for a catalog, and how a node finds them.

use kimquy_catalog::{CatalogId, PublisherParams, Record};
use std::sync::Arc;

use kimquy_content::ContentId;
use kimquy_erasure::{CodingParams, LayoutRecord};
use kimquy_net::dht::NodeId;
use kimquy_replicate::healing::default_threshold;
use kimquy_replicate::placement::{Holder, Limits, Placement};
use kimquy_replicate::standing::Standing;

use crate::locate::Location;
use crate::node::{Node, lock, now};

/// Nodes asked for shards that give the catalog no space and share what they
/// read. The DHT returns them in no particular order.
const READERS_ASKED: usize = 8;

/// The holders placement uses for a catalog: this node first, then every
/// holder with a current record whose shards this node counts.
pub(in crate::node) struct Holders {
  pub(in crate::node) keys: Vec<[u8; 32]>,
  entries: Vec<Holder>,
  limits: Limits,
  /// Places shards on `entries` within `limits`.
  pub(super) placement: Arc<Placement>,
  /// `healing.threshold`, when the catalog sets it.
  threshold: Option<u16>,
}

impl Holders {
  /// The placement entry of holder `index`: its capacity and the country
  /// and network it counts under.
  pub(in crate::node) fn entry(&self, index: usize) -> Option<&Holder> {
    self.entries.get(index)
  }

  /// Whether holder `index` gives the catalog space, so placement uses it
  /// and audits say whether its shards count.
  pub(in crate::node) fn gives_space(&self, index: usize) -> bool {
    self.entry(index).is_some_and(|holder| holder.capacity > 0)
  }

  /// Whether the shards that holder `index` claims count as live: it passed
  /// an audit, and gives this catalog space. One that only shares what it
  /// read may drop its shards at any time.
  pub(in crate::node) fn counts(&self, index: usize, standing: &Standing) -> bool {
    self.gives_space(index) && self.keys.get(index).is_some_and(|key| standing.proven(key))
  }

  pub(in crate::node) fn place(
    &self,
    content: &ContentId,
    group: usize,
    shards: usize,
  ) -> Vec<Option<usize>> {
    self
      .placement
      .place(&content.0, group as u32, shards as u16)
  }

  /// What placement depends on, in an order that does not follow the one
  /// the DHT gave the holders in.
  pub(super) fn placed_by(&self) -> (Vec<Holder>, Limits) {
    let mut entries = self.entries.clone();
    entries.retain(|holder| holder.capacity > 0);
    entries.sort_by_key(|holder| holder.node);
    (entries, self.limits)
  }

  /// The live shards each group of a file should keep: the threshold its
  /// record sets, then the catalog's, then the default for its coding. A
  /// threshold outside the range of the file's own coding is passed over,
  /// since a folder or a file may set another coding than its catalog.
  pub(in crate::node) fn threshold(&self, layout: &LayoutRecord, record: &Record) -> usize {
    self.threshold_of(layout.params(), &record.replication)
  }

  fn threshold_of(&self, coding: CodingParams, file: &PublisherParams) -> usize {
    [file.healing_threshold, self.threshold]
      .into_iter()
      .flatten()
      .map(usize::from)
      .find(|threshold| coding.check_heal_threshold(*threshold).is_ok())
      .unwrap_or_else(|| default_threshold(coding.data(), coding.total()))
  }
}

impl Node {
  /// The holders of `catalog` this node places shards on, itself with
  /// `space` bytes.
  pub(in crate::node) async fn holders(
    &self,
    catalog: CatalogId,
    space: u64,
    params: &PublisherParams,
  ) -> Holders {
    let me = self.network.public_key();
    let mut keys = vec![me];
    let own = self.own_location().await;
    let mut entries = vec![Holder {
      node: NodeId::of(&me).0,
      capacity: space,
      country: own.country,
      network: own.network,
    }];
    let (mut records, mut readers): (Vec<_>, Vec<_>) = self
      .network
      .dht()
      .holders(catalog.0)
      .await
      .into_iter()
      .partition(|record| record.capacity > 0);
    // Nodes that only share what they read come last, and few of them, so
    // asking every holder stays cheap however many read the catalog.
    readers.truncate(READERS_ASKED);
    records.append(&mut readers);
    let mut standing = lock(&self.standing);
    for record in records {
      if record.public_key == me {
        continue;
      }
      let declared = Location {
        country: record.country,
        network: record.network,
      };
      let location = self.located(&record.public_key, declared);
      let holder = Holder {
        node: NodeId::of(&record.public_key).0,
        capacity: record.capacity,
        country: location.country,
        network: location.network,
      };
      if standing.counts(&record.public_key, now()) {
        keys.push(record.public_key);
        entries.push(holder);
      }
    }
    let defaults = Limits::default();
    let limits = Limits {
      max_share_per_country: params
        .max_share_per_country
        .unwrap_or(defaults.max_share_per_country),
      max_share_per_network: params
        .max_share_per_network
        .unwrap_or(defaults.max_share_per_network),
    };
    Holders {
      keys,
      placement: Arc::new(Placement::new(&entries, limits)),
      entries,
      limits,
      threshold: params.healing_threshold,
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_file_threshold_wins_and_one_outside_the_coding_is_passed_over()
  -> Result<(), Box<dyn std::error::Error>> {
    let holders = Holders {
      keys: vec![],
      entries: vec![],
      limits: Limits::default(),
      placement: Arc::new(Placement::new(&[], Limits::default())),
      threshold: Some(38),
    };
    let unset = PublisherParams::default();
    let file = PublisherParams {
      healing_threshold: Some(20),
      ..PublisherParams::default()
    };
    let small = CodingParams::new(4, 4)?;
    assert_eq!(holders.threshold_of(CodingParams::DEFAULT, &file), 20);
    assert_eq!(holders.threshold_of(CodingParams::DEFAULT, &unset), 38);
    // 38 live shards cannot exist in a group of 8, which would rebuild forever.
    assert_eq!(holders.threshold_of(small, &unset), 7);
    Ok(())
  }
}
