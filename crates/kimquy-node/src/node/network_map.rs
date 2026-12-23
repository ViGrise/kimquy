//! The nodes this node knows and transfers files with, by where the IP data
//! places them, for a map.

use std::collections::HashMap;

use kimquy_net::Route;

use super::Node;
use super::file_transfers::{PeerId, PeerRates};

/// Most nodes a map shows: those that move files first.
const MOST_NODES: usize = 1000;

/// A node or a BitTorrent peer on the map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapNode {
  /// Who it is.
  pub id: PeerId,
  /// How it is reached, or its address in the DHT.
  pub route: Option<Route>,
  /// Where the IP data places its address; `None` behind a relay.
  pub country: Option<String>,
  /// Whether it is a contact in the DHT.
  pub contact: bool,
  /// Files that go to or come from it at the moment.
  pub files: u64,
  /// Bytes per second received from it.
  pub down: u64,
  /// Bytes per second sent to it.
  pub up: u64,
}

/// What a map of the network shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetworkMap {
  /// Where this node is; `None` without IP data or a direct address.
  pub country: Option<String>,
  /// The others, the fastest first.
  pub nodes: Vec<MapNode>,
}

impl Node {
  /// The contacts of this node and the peers it transfers files with. Asks
  /// no peer.
  pub fn network_map(&self) -> NetworkMap {
    let ip_data = self.ip_data();
    let dht = self.network.dht();
    let own = dht.own_record();
    let own = own.map(|record| ip_data.1.locate_any(record.addrs.iter().map(|a| a.ip())));
    let mut moving: HashMap<PeerId, PeerRates> = self.transfer_peers();
    let node = |id, rates: PeerRates, contact| {
      let country = match &rates.route {
        Some(Route::Direct(address)) => ip_data.1.locate(*address).country,
        _ => None,
      };
      MapNode {
        id,
        route: rates.route,
        country,
        contact,
        files: rates.files,
        down: rates.down,
        up: rates.up,
      }
    };
    let mut nodes = Vec::new();
    for record in dht.snapshot() {
      let id = PeerId::Node(record.public_key);
      let mut rates = moving.remove(&id).unwrap_or_default();
      if rates.route.is_none() {
        // The first address the IP data knows, as the counts by country take.
        let mut addresses = record.addrs.iter().map(|address| address.ip());
        let first = addresses.clone().next();
        let known = addresses.find(|ip| ip_data.1.locate(*ip).country.is_some());
        rates.route = known.or(first).map(Route::Direct);
      }
      rates.route = rates.route.or(record.relay.map(Route::Relay));
      nodes.push(node(id, rates, true));
    }
    nodes.extend(moving.into_iter().map(|(id, rates)| node(id, rates, false)));
    nodes.sort_by_key(|node| std::cmp::Reverse((node.files > 0, node.down + node.up)));
    nodes.truncate(MOST_NODES);
    NetworkMap {
      country: own.and_then(|location| location.country),
      nodes,
    }
  }
}
