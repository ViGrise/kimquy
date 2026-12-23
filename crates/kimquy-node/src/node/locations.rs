//! Where this node and the holders it meets are, from the node's IP data.

use kimquy_net::{Peer, Route};

use super::{Node, now};
use crate::locate::{Location, Place, relay_ips};
use crate::lock;

/// How long a relay's looked-up location is reused.
const RELAY_LOCATION_FOR: u64 = 60 * 60;
/// How long a holder counts where it was seen on a direct path while it is
/// reached through a relay alone, as long as a holder record lasts.
const DIRECT_FOR: u64 = 24 * 60 * 60;

/// Where a holder was seen.
#[derive(Debug, Clone)]
pub(super) struct Seen {
  location: Location,
  /// Whether its packets came from there, and not from its relay.
  direct: bool,
  at: u64,
}

impl Seen {
  /// Whether the holder itself was seen lately, which a sighting through a
  /// relay leaves as it is.
  fn is_near(&self) -> bool {
    self.direct && now().saturating_sub(self.at) < DIRECT_FOR
  }
}

impl Node {
  /// The location this node declares in its holder records: that of its
  /// first direct address the IP data knows, or for a relay-only node, that of
  /// its home relay, which is where peers see it.
  pub(crate) async fn own_location(&self) -> Location {
    if !self.ip_data().1.is_some() {
      return Location::default();
    }
    let addr = self.network.addr();
    if !self.is_relay_only() {
      return self.ip_data().1.locate_any(addr.ip_addrs().map(|a| a.ip()));
    }
    match addr.relay_urls().next() {
      Some(relay) => self.relay_location(relay.as_str()).await,
      None => Location::default(),
    }
  }

  /// Whether every connection of this node goes through a relay.
  fn is_relay_only(&self) -> bool {
    self.relay_proxy.is_some() || self.wire.is_some()
  }

  /// Whether this node's relay rules let it call `key`: a relay-only node
  /// calls peers through the relays its operator named alone.
  pub(super) async fn may_call(&self, key: &[u8; 32]) -> bool {
    if !self.is_relay_only() {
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
  /// direct address and that was not seen directly for a day, because a holder may be
  /// reached through its relay before a direct path opens.
  pub(super) async fn observe(&self, key: [u8; 32], peer: &Peer) {
    if !self.ip_data().1.is_some() {
      return;
    }
    let route = peer.route();
    let direct = matches!(route, Some(Route::Direct(_)));
    if !direct && lock(&self.seen).get(&key).is_some_and(Seen::is_near) {
      return;
    }
    let location = match route {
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
      lock(&self.seen).insert(
        key,
        Seen {
          location,
          direct,
          at: now(),
        },
      );
    }
  }

  /// Where the holder `key` counts, which says it is at `declared`: where
  /// this node saw it, if anywhere. A holder that declares nothing and was
  /// seen through its relay alone counts nowhere, because it may be behind a
  /// NAT and far from the relay.
  pub(super) fn located(&self, key: &[u8; 32], declared: Location) -> Location {
    let seen = lock(&self.seen).get(key).cloned();
    let known = seen.filter(|seen| seen.direct || declared != Location::default());
    Location::checked(declared, known.map(|seen| seen.location).as_ref())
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
