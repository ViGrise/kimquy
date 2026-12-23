//! Bans: a peer that keeps sending messages the protocols do not allow, or
//! more requests than the operator lets one peer make, is turned away for a
//! while. A peer counts under its key, and under its address when it
//! connects directly from a public one, because a key costs nothing to
//! replace. Bans are kept in memory and are separate from the standing of
//! holders, which says whether their shards count.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use iroh::endpoint::{Connection, IncomingAddr, ReadToEndError, RecvStream, SendStream};
use iroh::protocol::{IncomingFilter, IncomingFilterOutcome};

use crate::peer::route_of;
use crate::{NetError, Provider, Route, stream_error};

/// Malformed messages within the ban time that lead to a ban. Several nodes
/// may share an address, so one message of a faulty node bans nobody.
const MALFORMED_BEFORE_BAN: u64 = 10;

/// Window over which `serve.peer_requests` counts.
const REQUEST_WINDOW: Duration = Duration::from_secs(60);

/// Entries kept of each kind before the ones closest to their end go.
const KEPT: usize = 4096;

/// What a peer is counted under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Origin {
  Key([u8; 32]),
  /// An IPv4 address, or the /64 of an IPv6 address.
  Address(IpAddr),
}

/// The address to count a direct peer under. `None` for an address that is
/// not public: behind a local proxy or NAT it may stand for every peer.
fn public_origin(ip: IpAddr) -> Option<Origin> {
  match ip.to_canonical() {
    IpAddr::V4(ip) => {
      let [a, b, ..] = ip.octets();
      let carrier_nat = a == 100 && (64..128).contains(&b);
      let local = ip.is_loopback() || ip.is_private() || ip.is_link_local() || carrier_nat;
      (!local).then_some(Origin::Address(IpAddr::V4(ip)))
    }
    IpAddr::V6(ip) => {
      let local = ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local();
      let network = Ipv6Addr::from_bits(ip.to_bits() & !u128::from(u64::MAX));
      (!local).then_some(Origin::Address(IpAddr::V6(network)))
    }
  }
}

#[derive(Debug, Clone, Copy)]
struct Count {
  events: u64,
  until: Instant,
}

/// Events per origin, each origin over a window that starts with its first.
type Counts = HashMap<Origin, Count>;

/// Counts one event of `origin` and returns how many its window has.
fn count(counts: &mut Counts, origin: Origin, window: Duration, now: Instant) -> u64 {
  make_room(counts, &origin, now, |count| count.until);
  let fresh = Count {
    events: 0,
    until: now + window,
  };
  let count = counts.entry(origin).or_insert(fresh);
  if count.until <= now {
    *count = fresh;
  }
  count.events += 1;
  count.events
}

/// Drops ended entries, then the one closest to its end, when `origin` would
/// be one too many.
fn make_room<T>(
  entries: &mut HashMap<Origin, T>,
  origin: &Origin,
  now: Instant,
  until: impl Fn(&T) -> Instant,
) {
  if entries.len() < KEPT || entries.contains_key(origin) {
    return;
  }
  entries.retain(|_, entry| until(entry) > now);
  if entries.len() >= KEPT {
    // Keys are free and addresses are not, so keys make room first.
    let first = entries
      .iter()
      .min_by_key(|(origin, entry)| (matches!(origin, Origin::Address(_)), until(entry)))
      .map(|(origin, _)| *origin);
    if let Some(first) = first {
      entries.remove(&first);
    }
  }
}

#[derive(Debug, Default)]
struct State {
  malformed: Counts,
  requests: Counts,
  banned: HashMap<Origin, Instant>,
}

/// Who is turned away, and what brings others closer to it.
#[derive(Debug)]
struct Bans {
  /// `serve.ban_time` in seconds; zero bans nobody.
  time: AtomicU64,
  /// `serve.peer_requests`; 0 for no limit.
  requests: AtomicU64,
  state: Mutex<State>,
}

impl Bans {
  fn state(&self) -> std::sync::MutexGuard<'_, State> {
    self.state.lock().unwrap_or_else(|p| p.into_inner())
  }

  fn time(&self) -> Duration {
    Duration::from_secs(self.time.load(Ordering::Relaxed))
  }

  fn banned(&self, origins: &[Origin], now: Instant) -> bool {
    let state = self.state();
    origins
      .iter()
      .any(|origin| state.banned.get(origin).is_some_and(|until| *until > now))
  }

  fn malformed(&self, origins: &[Origin], now: Instant) {
    let time = self.time();
    if time.is_zero() {
      return;
    }
    let state = &mut *self.state();
    for origin in origins {
      if count(&mut state.malformed, *origin, time, now) >= MALFORMED_BEFORE_BAN {
        state.malformed.remove(origin);
        ban(&mut state.banned, *origin, now, time);
      }
    }
  }

  fn request(&self, origins: &[Origin], now: Instant) {
    let (time, requests) = (self.time(), self.requests.load(Ordering::Relaxed));
    if time.is_zero() || requests == 0 {
      return;
    }
    let state = &mut *self.state();
    for origin in origins {
      if count(&mut state.requests, *origin, REQUEST_WINDOW, now) > requests {
        state.requests.remove(origin);
        ban(&mut state.banned, *origin, now, time);
      }
    }
  }
}

fn ban(banned: &mut HashMap<Origin, Instant>, origin: Origin, now: Instant, time: Duration) {
  make_room(banned, &origin, now, |until| *until);
  banned.insert(origin, now + time);
}

/// Turns banned peers away from every protocol the node serves.
#[derive(Clone)]
pub(crate) struct Guard {
  bans: Arc<Bans>,
  provider: Arc<dyn Provider>,
}

impl Guard {
  pub(crate) fn new(ban_time: u64, peer_requests: u64, provider: Arc<dyn Provider>) -> Self {
    Self {
      bans: Arc::new(Bans {
        time: AtomicU64::new(ban_time),
        requests: AtomicU64::new(peer_requests),
        state: Mutex::default(),
      }),
      provider,
    }
  }

  /// Bans from now on for `ban_time` seconds, and after `peer_requests` in
  /// a minute. Bans already given keep their end.
  pub(crate) fn set(&self, ban_time: u64, peer_requests: u64) {
    self.bans.time.store(ban_time, Ordering::Relaxed);
    self.bans.requests.store(peer_requests, Ordering::Relaxed);
  }

  /// Refuses connections of banned peers before the handshake.
  pub(crate) fn filter(&self) -> IncomingFilter {
    let bans = Arc::clone(&self.bans);
    Arc::new(move |incoming| {
      let origin = match incoming.remote_addr() {
        IncomingAddr::Ip(addr) => public_origin(addr.ip()),
        IncomingAddr::Relay { endpoint_id, .. } => Some(Origin::Key(*endpoint_id.as_bytes())),
        _ => None,
      };
      if bans.banned(origin.as_slice(), Instant::now()) {
        IncomingFilterOutcome::Reject
      } else {
        IncomingFilterOutcome::Accept
      }
    })
  }

  pub(crate) fn visitor(&self, connection: Connection) -> Visitor {
    Visitor {
      guard: self.clone(),
      connection,
    }
  }
}

/// A connection a peer opened to this node.
#[derive(Clone)]
pub(crate) struct Visitor {
  guard: Guard,
  connection: Connection,
}

impl Visitor {
  pub(crate) fn key(&self) -> [u8; 32] {
    *self.connection.remote_id().as_bytes()
  }

  /// The path that carries the peer's packets. A peer may name any address
  /// as another one.
  pub(crate) fn route(&self) -> Option<Route> {
    let paths = self.connection.paths();
    let selected = paths.iter().find(|path| path.is_selected());
    selected.and_then(|path| route_of(path.remote_addr()))
  }

  fn origins(&self) -> Vec<Origin> {
    let mut origins = vec![Origin::Key(self.key())];
    // A peer may name any address as a path to it. Only the selected path
    // carries its packets.
    for path in self.connection.paths().iter().filter(|p| p.is_selected()) {
      if let iroh::TransportAddr::Ip(addr) = path.remote_addr() {
        origins.extend(public_origin(addr.ip()));
      }
    }
    origins
  }

  /// The stream of the peer's next request; `None` once the connection
  /// ended or the peer is banned.
  pub(crate) async fn next(&self) -> Option<(SendStream, RecvStream)> {
    let streams = self.connection.accept_bi().await.ok()?;
    let (bans, now) = (&self.guard.bans, Instant::now());
    let origins = self.origins();
    if bans.requests.load(Ordering::Relaxed) > 0 && !self.guard.provider.audited_holder(&self.key())
    {
      bans.request(&origins, now);
    }
    if bans.banned(&origins, now) {
      self.connection.close(1u32.into(), b"banned");
      return None;
    }
    Some(streams)
  }

  /// Reads a whole request of at most `max` bytes.
  pub(crate) async fn read(&self, recv: &mut RecvStream, max: usize) -> Result<Vec<u8>, NetError> {
    recv.read_to_end(max).await.map_err(|e| {
      if matches!(e, ReadToEndError::TooLong) {
        self.malformed();
      }
      stream_error(e)
    })
  }

  /// Counts a message the protocol does not allow against the peer.
  pub(crate) fn malformed(&self) {
    self.guard.bans.malformed(&self.origins(), Instant::now());
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn bans(requests: u64) -> Bans {
    Bans {
      time: AtomicU64::new(600),
      requests: AtomicU64::new(requests),
      state: Mutex::default(),
    }
  }

  fn at(ip: &str) -> Option<Origin> {
    ip.parse().ok().and_then(public_origin)
  }

  #[test]
  fn changing_keys_does_not_shed_the_count_of_an_address() -> Result<(), &'static str> {
    let bans = bans(0);
    let now = Instant::now();
    let address = at("2001:db8:1:2::1").ok_or("a public address")?;
    let neighbor = at("2001:db8:1:2:ffff::9").ok_or("a public address")?;
    for key in 0..9 {
      bans.malformed(&[Origin::Key([key; 32]), address], now);
    }
    assert!(!bans.banned(&[neighbor], now));
    bans.malformed(&[Origin::Key([9; 32]), neighbor], now);
    assert!(bans.banned(&[address], now), "one /64 counts as one peer");
    assert!(!bans.banned(&[Origin::Key([9; 32])], now));
    assert!(!bans.banned(&[address], now + Duration::from_secs(600)));
    Ok(())
  }

  #[test]
  fn an_address_that_may_stand_for_many_peers_is_not_counted() {
    for ip in [
      "127.0.0.1",
      "172.17.0.1",
      "100.64.3.4",
      "::ffff:192.168.1.1",
      "fd00::1",
      "fe80::1",
    ] {
      assert_eq!(at(ip), None, "{ip}");
    }
    assert_eq!(at("::ffff:203.0.113.5"), at("203.0.113.5"));
  }

  #[test]
  fn free_keys_do_not_push_out_a_banned_address() -> Result<(), &'static str> {
    let bans = bans(1);
    let now = Instant::now();
    let address = at("203.0.113.5").ok_or("a public address")?;
    for _ in 0..2 {
      bans.request(&[address], now);
    }
    for n in 0..=KEPT as u64 {
      let mut key = [0; 32];
      key[..8].copy_from_slice(&n.to_le_bytes());
      for _ in 0..2 {
        bans.request(&[Origin::Key(key)], now + Duration::from_secs(1));
      }
    }
    assert!(bans.banned(&[address], now));
    assert!(bans.state().banned.len() <= KEPT);
    Ok(())
  }
}
