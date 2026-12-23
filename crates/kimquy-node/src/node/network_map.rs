//! The nodes this node knows and transfers files with, by where the IP data
//! places them, for a map.

use std::collections::{BTreeSet, HashMap};
use std::net::IpAddr;

use kimquy_net::Route;

use super::Node;
use super::file_transfers::{PeerId, PeerRates};
use crate::locate::Place;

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
  /// About where in the country, with `ip_data.city`.
  pub place: Option<Place>,
  /// Whether it is a contact in the DHT.
  pub contact: bool,
  /// Files that go to or come from it at the moment.
  pub files: u64,
  /// Bytes per second received from it.
  pub down: u64,
  /// Bytes per second sent to it.
  pub up: u64,
}

/// A relay that peers are reached through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapRelay {
  /// Its URL, as in the route of the peers behind it.
  pub url: String,
  /// Where the IP data places it.
  pub country: Option<String>,
  /// About where in the country, with `ip_data.city`.
  pub place: Option<Place>,
}

/// What a map of the network shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetworkMap {
  /// Where this node is; `None` without IP data or a direct address.
  pub country: Option<String>,
  /// About where in the country, with `ip_data.city`.
  pub place: Option<Place>,
  /// Whether the node has the data to tell places by city.
  pub cities: bool,
  /// The others, the fastest first.
  pub nodes: Vec<MapNode>,
  /// The relays that files move through. The peers behind them have no
  /// place of their own.
  pub relays: Vec<MapRelay>,
}

impl Node {
  /// The contacts of this node and the peers it transfers files with. Asks
  /// no peer.
  pub async fn network_map(&self) -> NetworkMap {
    let ip_data = self.ip_data();
    let dht = self.network.dht();
    let own: Vec<IpAddr> = dht
      .own_record()
      .into_iter()
      .flat_map(|record| record.addrs)
      .map(|address| address.ip())
      .collect();
    let mut moving: HashMap<PeerId, PeerRates> = self.transfer_peers();
    let node = |id, rates: PeerRates, contact| {
      let (country, place) = match &rates.route {
        Some(Route::Direct(address)) => (
          ip_data.1.locate(*address).country,
          ip_data.1.place(*address),
        ),
        _ => (None, None),
      };
      MapNode {
        id,
        route: rates.route,
        country,
        place,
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
    // Only relays in use are looked up: the connection resolved their names,
    // while a contact may name any host as its relay.
    let used: BTreeSet<String> = nodes
      .iter()
      .filter(|node: &&MapNode| node.files > 0)
      .filter_map(|node| match &node.route {
        Some(Route::Relay(url)) => Some(url.clone()),
        _ => None,
      })
      .collect();
    let mut relays = Vec::new();
    for url in used {
      let seen = self.relay_seen(&url).await;
      relays.push(MapRelay {
        url,
        country: seen.location.country,
        place: seen.place,
      });
    }
    NetworkMap {
      country: ip_data.1.locate_any(own.iter().copied()).country,
      place: own.iter().find_map(|ip| ip_data.1.place(*ip)),
      cities: ip_data.1.knows_cities(),
      nodes,
      relays,
    }
  }
}
