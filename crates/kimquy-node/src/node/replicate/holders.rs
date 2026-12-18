//! The holders placement uses for a catalog, and how a node finds them.

use kimquy_catalog::{CatalogId, PublisherParams};
use kimquy_content::ContentId;
use kimquy_erasure::LayoutRecord;
use kimquy_net::dht::NodeId;
use kimquy_replicate::healing::default_threshold;
use kimquy_replicate::placement::{Holder, Limits, place_group};

use crate::locate::Location;
use crate::node::{Node, lock, now};

/// The holders placement uses for a catalog: this node first, then every
/// holder with a current record whose shards this node counts.
pub(in crate::node) struct Holders {
  pub(in crate::node) keys: Vec<[u8; 32]>,
  placement: Vec<Holder>,
  limits: Limits,
  /// `healing.threshold`, when the catalog sets it.
  threshold: Option<u16>,
}

impl Holders {
  /// The placement entry of holder `index`: its capacity and the country
  /// and network it counts under.
  pub(in crate::node) fn entry(&self, index: usize) -> Option<&Holder> {
    self.placement.get(index)
  }

  pub(in crate::node) fn place(
    &self,
    content: &ContentId,
    group: usize,
    shards: usize,
  ) -> Vec<Option<usize>> {
    place_group(
      &self.placement,
      &content.0,
      group as u32,
      shards as u16,
      self.limits,
    )
  }

  pub(in crate::node) fn threshold(&self, layout: &LayoutRecord) -> usize {
    let params = layout.params();
    self.threshold.map_or_else(
      || default_threshold(params.data(), params.total()),
      usize::from,
    )
  }
}

impl Node {
  /// The holders of `catalog` this node places shards on.
  pub(in crate::node) async fn holders(
    &self,
    catalog: CatalogId,
    quota: u64,
    params: &PublisherParams,
  ) -> Holders {
    let me = self.network.public_key();
    let mut keys = vec![me];
    let own = self.own_location().await;
    let mut placement = vec![Holder {
      node: NodeId::of(&me).0,
      capacity: quota,
      country: own.country,
      network: own.network,
    }];
    let records = self.network.dht().holders(catalog.0).await;
    let mut standing = lock(&self.standing);
    for record in records {
      if record.public_key == me {
        continue;
      }
      let declared = Location {
        country: record.country,
        network: record.network,
      };
      let location = Location::checked(declared, self.seen(&record.public_key).as_ref());
      let holder = Holder {
        node: NodeId::of(&record.public_key).0,
        capacity: record.capacity,
        country: location.country,
        network: location.network,
      };
      if standing.counts(&record.public_key, now()) {
        keys.push(record.public_key);
        placement.push(holder);
      }
    }
    let limits = Limits::default();
    Holders {
      keys,
      placement,
      threshold: params.healing_threshold,
      limits: Limits {
        max_share_per_country: params
          .max_share_per_country
          .unwrap_or(limits.max_share_per_country),
        max_share_per_network: params
          .max_share_per_network
          .unwrap_or(limits.max_share_per_network),
      },
    }
  }
}
