//! Where this node and the holders it meets are, from the node's IP data.

use kimquy_net::{Peer, Route};

use super::{Node, now};
use crate::locate::{Location, Place, relay_ips};
use crate::lock;

/// How long a relay's looked-up location is reused.
const RELAY_LOCATION_FOR: u64 = 60 * 60;

impl Node {
  /// The location this node declares in its holder records: that of its
  /// first direct address the IP data knows, or for a node without direct
  /// addresses, that of its home relay, which is where peers see it.
  pub(super) async fn own_location(&self) -> Location {
    if !self.ip_data().1.is_some() {
      return Location::default();
    }
    let Some(record) = self.network.dht().own_record() else {
      return Location::default();
    };
    if !record.addrs.is_empty() {
      return self
        .ip_data()
        .1
        .locate_any(record.addrs.iter().map(|a| a.ip()));
    }
    match &record.relay {
      Some(relay) => self.relay_location(relay).await,
      None => Location::default(),
    }
  }

  /// Whether this node's relay rules let it call `key`: a relay-only node
  /// calls peers through the relays its operator named alone.
  pub(super) async fn may_call(&self, key: &[u8; 32]) -> bool {
    if self.relay_proxy.is_none() && self.wire.is_none() {
      return true;
    }
    let Some(addr) = self.network.dht().resolve(key).await else {
      return true;
    };
    let named = self.config().relay_endpoints();
    addr.relay_urls().any(|url| {
      kimquy_wire::bridge::relay_endpoint(url.as_str()).is_ok_and(|r| named.contains(&r))
    })
  }

  /// Records where the holder `key` is, from the route `peer` takes. A
  /// relay route counts only for a holder whose address record lists no
  /// direct address, because a holder with one may be reached through its
  /// relay before a direct path opens.
  pub(super) async fn observe(&self, key: [u8; 32], peer: &Peer) {
    if !self.ip_data().1.is_some() {
      return;
    }
    let location = match peer.route() {
      Some(Route::Direct(ip)) => self.ip_data().1.locate(ip),
      Some(Route::Relay(url)) => {
        let relay_fronted = self
          .network
          .dht()
          .resolve(&key)
          .await
          .is_some_and(|addr| addr.ip_addrs().next().is_none());
        if !relay_fronted {
          return;
        }
        self.relay_location(&url).await
      }
      None => return,
    };
    if location != Location::default() {
      lock(&self.seen).insert(key, location);
    }
  }

  /// Where this node saw the holder `key`, if anywhere.
  pub(super) fn seen(&self, key: &[u8; 32]) -> Option<Location> {
    lock(&self.seen).get(key).cloned()
  }

  /// The location of the relay at `url`.
  async fn relay_location(&self, url: &str) -> Location {
    self.relay_seen(url).await.location
  }

  /// Where the relay at `url` is. A node whose relay connections go through a
  /// pluggable transport looks up no relay, since resolving its name outside
  /// the transport would show the network a Kimquy relay name.
  pub(super) async fn relay_seen(&self, url: &str) -> RelaySeen {
    if self.wire.is_some() {
      return RelaySeen::default();
    }
    let cities = self.ip_data().1.knows_cities();
    if let Some(seen) = lock(&self.relays).get(url)
      && now().saturating_sub(seen.at) < RELAY_LOCATION_FOR
      && seen.cities == cities
    {
      return seen.clone();
    }
    let ips = relay_ips(url).await;
    let ip_data = self.ip_data();
    let seen = RelaySeen {
      location: ip_data.1.locate_any(ips.iter().copied()),
      place: ips.iter().find_map(|ip| ip_data.1.place(*ip)),
      cities,
      at: now(),
    };
    lock(&self.relays).insert(url.to_string(), seen.clone());
    seen
  }
}

/// Where a relay was when it was looked up.
#[derive(Debug, Clone, Default)]
pub(super) struct RelaySeen {
  pub(super) location: Location,
  pub(super) place: Option<Place>,
  /// Whether the IP data had cities then.
  cities: bool,
  at: u64,
}
