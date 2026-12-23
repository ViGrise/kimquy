//! What the node moves at the moment, by file: what it reads, takes to
//! hold, serves and seeds, at which rate and with which peers. It says who
//! reads what, so it stays in memory and ends soon after the last byte.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kimquy_bittorrent::Swarm;
use kimquy_catalog::CatalogId;
use kimquy_content::ContentId;
use kimquy_net::Route;

use super::Node;
use crate::{NodeError, lock};

/// Seconds a rate is the mean of. A shard counts when all of it arrived, so
/// a shorter time would show the rate jump.
const RATE_SECONDS: u64 = 10;

/// How long a transfer that moves nothing is still shown.
const IDLE: Duration = Duration::from_secs(20);

/// Most files, and most peers of one, that are counted at a time: peers
/// choose what they ask for, and their number is up to them.
const MOST_FILES: usize = 1024;
const MOST_PEERS: usize = 256;

/// Most transfers one answer lists, the fastest first.
const LISTED: usize = 500;

/// Most cells that show the progress of a file.
const CELLS: usize = 80;

/// Why a file is moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Flow {
  /// Someone on this node reads it.
  Reading,
  /// The node takes the shards placement assigns to it.
  Holding,
  /// Other nodes fetch shards from this one.
  Serving,
  /// BitTorrent peers fetch it from this node.
  Seeding,
}

impl Flow {
  /// Every flow.
  pub const ALL: [Self; 4] = [Self::Reading, Self::Holding, Self::Serving, Self::Seeding];

  /// Its name in answers.
  pub fn name(self) -> &'static str {
    match self {
      Self::Reading => "reading",
      Self::Holding => "holding",
      Self::Serving => "serving",
      Self::Seeding => "seeding",
    }
  }

  /// The flow called `name`.
  pub fn from_name(name: &str) -> Option<Self> {
    Self::ALL.into_iter().find(|flow| flow.name() == name)
  }
}

/// Someone a node transfers files with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PeerId {
  /// A node, by its public key.
  Node([u8; 32]),
  /// A BitTorrent peer, by its address.
  Address(IpAddr),
}

impl fmt::Display for PeerId {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Self::Node(key) => key.iter().try_for_each(|byte| write!(f, "{byte:02x}")),
      Self::Address(address) => address.fmt(f),
    }
  }
}

impl FromStr for PeerId {
  type Err = NodeError;

  fn from_str(text: &str) -> Result<Self, NodeError> {
    kimquy_content::read_hex(text)
      .map(Self::Node)
      .or_else(|| text.parse().ok().map(Self::Address))
      .ok_or_else(|| NodeError::Refused(format!("{text} is no public key or IP address")))
  }
}

/// What goes to and from one peer, over all files.
#[derive(Debug, Default)]
pub(super) struct PeerRates {
  pub(super) route: Option<Route>,
  pub(super) files: u64,
  pub(super) down: u64,
  pub(super) up: u64,
}

/// A file on its way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileTransfer {
  /// The file.
  pub content: ContentId,
  /// Why it moves.
  pub flow: Flow,
  /// The first catalog that lists it, with its path and size there; `None`
  /// when no catalog on this node does.
  pub listed: Option<(CatalogId, String, u64)>,
  /// Whether the node rebuilds shards that holders lost.
  pub healing: bool,
  /// Groups done and to do; `None` where only the other side knows.
  pub groups: Option<(u64, u64)>,
  /// Bytes received since the transfer began.
  pub received: u64,
  /// Bytes sent.
  pub sent: u64,
  /// Bytes per second received.
  pub down: u64,
  /// Bytes per second sent.
  pub up: u64,
  /// Seconds left at the pace so far.
  pub left: Option<u64>,
  /// Peers that took part a moment ago.
  pub peers: u64,
  /// External sources that sent bytes.
  pub sources: Vec<String>,
}

/// A peer of a transfer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferPeer {
  /// The public key of a node; `None` for a BitTorrent peer.
  pub public_key: Option<[u8; 32]>,
  /// How it is reached.
  pub route: Option<Route>,
  /// Where the IP data places its address.
  pub country: Option<String>,
  /// The program a BitTorrent peer runs.
  pub client: Option<String>,
  /// Bytes received from it.
  pub received: u64,
  /// Bytes sent to it.
  pub sent: u64,
  /// Bytes per second received from it.
  pub down: u64,
  /// Bytes per second sent to it.
  pub up: u64,
}

/// A transfer with its peers and progress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferDetails {
  /// The transfer.
  pub transfer: FileTransfer,
  /// Its peers, the fastest first.
  pub peers: Vec<TransferPeer>,
  /// Percent done of each run of groups, in the order of the file; empty
  /// where the progress is not known. Each run has the same number of
  /// groups, except the last.
  pub cells: Vec<u8>,
}

/// Bytes counted in one direction.
#[derive(Debug, Clone, Default)]
struct Meter {
  total: u64,
  /// Bytes by second since the book began, the latest last.
  seconds: VecDeque<(u64, u64)>,
}

impl Meter {
  /// Counts `bytes` that took from second `from` to second `to`.
  fn add(&mut self, bytes: u64, from: u64, to: u64) {
    self.total += bytes;
    let from = from.min(to);
    let each = bytes / (to - from + 1);
    let first = from.max((to + 1).saturating_sub(RATE_SECONDS));
    for second in first..=to {
      // What does not divide evenly goes to the last second.
      let part = if second == to {
        bytes - each * (to - from)
      } else {
        each
      };
      match self.seconds.iter_mut().find(|(at, _)| *at == second) {
        Some((_, sum)) => *sum += part,
        None => self.seconds.push_back((second, part)),
      }
    }
    self.seconds.retain(|(at, _)| at + RATE_SECONDS > to);
  }

  fn rate(&self, now: u64) -> u64 {
    let recent = self
      .seconds
      .iter()
      .filter(|(at, _)| at + RATE_SECONDS > now);
    recent.map(|(_, bytes)| bytes).sum::<u64>() / RATE_SECONDS
  }
}

#[derive(Debug, Clone, Default)]
struct PeerMeters {
  route: Option<Route>,
  down: Meter,
  up: Meter,
  touched: u64,
}

#[derive(Debug, Default)]
struct Transfer {
  began: u64,
  touched: u64,
  /// Pieces of work that hold it open.
  running: usize,
  healing: bool,
  /// Whether each group is done.
  groups: Option<Vec<bool>>,
  down: Meter,
  up: Meter,
  peers: HashMap<[u8; 32], PeerMeters>,
  sources: BTreeMap<String, u64>,
}

/// What was last seen of a torrent.
#[derive(Debug, Default)]
struct SwarmMeters {
  down: Meter,
  up: Meter,
  peers: HashMap<SocketAddr, SwarmPeerMeters>,
}

#[derive(Debug, Default)]
struct SwarmPeerMeters {
  client: Option<String>,
  down: Meter,
  up: Meter,
}

/// Counts what grew from `meter.total` to `total` since second `from`. What
/// was there at the first look has no time, so it counts in the total alone.
fn follow(meter: &mut Meter, total: u64, from: Option<u64>, now: u64) {
  match from {
    Some(from) => meter.add(total.saturating_sub(meter.total), from + 1, now),
    None => meter.total = total,
  }
}

#[derive(Debug, Default)]
struct Swarms {
  /// The file of each torrent the node seeds or reads.
  files: HashMap<[u8; 20], ContentId>,
  seen: HashMap<[u8; 20], (bool, SwarmMeters)>,
  /// When the torrents were last looked at.
  looked: Option<u64>,
}

type Key = (ContentId, Flow);

/// Every transfer of a node.
#[derive(Debug)]
pub(crate) struct TransferBook {
  start: Instant,
  transfers: Mutex<HashMap<Key, Transfer>>,
  swarms: Mutex<Swarms>,
}

impl Default for TransferBook {
  fn default() -> Self {
    Self {
      start: Instant::now(),
      transfers: Mutex::default(),
      swarms: Mutex::default(),
    }
  }
}

/// Keeps a transfer listed until it is dropped.
pub(crate) struct Running {
  book: Arc<TransferBook>,
  key: Key,
}

impl Running {
  /// Marks the group at place `at` of those to do as done.
  pub(crate) fn done(&self, at: usize) {
    let mut transfers = lock(&self.book.transfers);
    let groups = transfers
      .get_mut(&self.key)
      .and_then(|transfer| transfer.groups.as_mut());
    if let Some(done) = groups.and_then(|groups| groups.get_mut(at)) {
      *done = true;
    }
  }
}

impl Drop for Running {
  fn drop(&mut self) {
    let now = self.book.second(Instant::now());
    let mut transfers = lock(&self.book.transfers);
    let Some(transfer) = transfers.get_mut(&self.key) else {
      return;
    };
    transfer.running = transfer.running.saturating_sub(1);
    transfer.touched = now;
    // A round of replication goes over many files that move nothing.
    if transfer.running == 0 && transfer.down.total + transfer.up.total == 0 {
      transfers.remove(&self.key);
    }
  }
}

impl TransferBook {
  fn second(&self, at: Instant) -> u64 {
    at.saturating_duration_since(self.start).as_secs()
  }

  /// Lists `content` as moving for `flow`, with `groups` to do.
  pub(crate) fn begin(self: &Arc<Self>, content: ContentId, flow: Flow, groups: usize) -> Running {
    let key = (content, flow);
    let now = self.second(Instant::now());
    let mut transfers = lock(&self.transfers);
    let transfer = transfers.entry(key).or_default();
    if transfer.running == 0 {
      *transfer = Transfer {
        began: now,
        groups: Some(vec![false; groups]),
        ..Transfer::default()
      };
    }
    transfer.running += 1;
    transfer.touched = now;
    Running {
      book: Arc::clone(self),
      key,
    }
  }

  /// Changes the transfer `key`, which begins with this when it is not
  /// listed; a book that is full of others leaves it out.
  fn change(&self, key: Key, change: impl FnOnce(&mut Transfer, u64)) {
    let now = self.second(Instant::now());
    let mut transfers = lock(&self.transfers);
    if transfers.len() >= MOST_FILES && !transfers.contains_key(&key) {
      transfers.retain(|_, transfer| transfer.is_shown(now));
      if transfers.len() >= MOST_FILES {
        return;
      }
    }
    let transfer = transfers.entry(key).or_insert_with(|| Transfer {
      began: now,
      ..Transfer::default()
    });
    transfer.touched = now;
    change(transfer, now);
  }

  /// Counts `bytes` of `content` that came from the node `peer` since
  /// `asked`.
  pub(crate) fn received(
    &self,
    content: ContentId,
    flow: Flow,
    peer: [u8; 32],
    route: Option<Route>,
    bytes: usize,
    asked: Instant,
  ) {
    let from = self.second(asked);
    self.change((content, flow), |transfer, now| {
      transfer.down.add(bytes as u64, from, now);
      if let Some(peer) = transfer.peer(peer, route, now) {
        peer.down.add(bytes as u64, from, now);
      }
    });
  }

  /// Counts `bytes` of `content` that went to the node `peer` since `began`.
  pub(crate) fn sent(
    &self,
    content: ContentId,
    peer: [u8; 32],
    route: Option<Route>,
    bytes: usize,
    began: Instant,
  ) {
    let from = self.second(began);
    self.change((content, Flow::Serving), |transfer, now| {
      transfer.up.add(bytes as u64, from, now);
      if let Some(peer) = transfer.peer(peer, route, now) {
        peer.up.add(bytes as u64, from, now);
      }
    });
  }

  /// Counts `bytes` of `content` that the external source `name` sent since
  /// `asked`.
  pub(crate) fn sourced(
    &self,
    content: ContentId,
    flow: Flow,
    name: &str,
    bytes: u64,
    asked: Instant,
  ) {
    let from = self.second(asked);
    self.change((content, flow), |transfer, now| {
      transfer.down.add(bytes, from, now);
      *transfer.sources.entry(name.to_string()).or_default() += bytes;
    });
  }

  /// Marks that shards of `content` are rebuilt.
  pub(crate) fn healing(&self, content: ContentId) {
    self.change((content, Flow::Holding), |transfer, _| {
      transfer.healing = true;
    });
  }

  /// Names the file whose torrent is `infohash`.
  pub(crate) fn names_torrent(&self, infohash: [u8; 20], content: ContentId) {
    lock(&self.swarms).files.insert(infohash, content);
  }

  /// Forgets the torrents of files the node neither seeds nor reads.
  pub(crate) fn keep_torrents(&self, kept: impl Fn(&[u8; 20]) -> bool) {
    lock(&self.swarms)
      .files
      .retain(|infohash, _| kept(infohash));
  }

  /// Takes what the BitTorrent client says of its torrents.
  fn look(&self, swarms: Vec<Swarm>) {
    let now = self.second(Instant::now());
    let mut known = lock(&self.swarms);
    let from = known.looked.filter(|at| *at < now);
    if known.looked == Some(now) {
      return;
    }
    known.looked = Some(now);
    let mut before = std::mem::take(&mut known.seen);
    for swarm in swarms {
      let earlier = before.remove(&swarm.infohash);
      let since = from.filter(|_| earlier.is_some());
      let (_, mut meters) = earlier.unwrap_or_default();
      follow(&mut meters.down, swarm.received, since, now);
      follow(&mut meters.up, swarm.sent, since, now);
      let mut peers = std::mem::take(&mut meters.peers);
      for peer in swarm.peers.into_iter().take(MOST_PEERS) {
        let known = peers.remove(&peer.address);
        let since = from.filter(|_| known.is_some());
        let mut known = known.unwrap_or_default();
        known.client = peer.client;
        follow(&mut known.down, peer.received, since, now);
        follow(&mut known.up, peer.sent, since, now);
        meters.peers.insert(peer.address, known);
      }
      known.seen.insert(swarm.infohash, (swarm.seeded, meters));
    }
  }
}

impl Transfer {
  /// Whether it moves something, or did a moment ago. Work that found
  /// nothing to move is not shown.
  fn is_shown(&self, now: u64) -> bool {
    self.running > 0 || now.saturating_sub(self.touched) < IDLE.as_secs()
  }

  fn peer(&mut self, key: [u8; 32], route: Option<Route>, now: u64) -> Option<&mut PeerMeters> {
    if self.peers.len() >= MOST_PEERS && !self.peers.contains_key(&key) {
      self.peers.retain(|_, peer| peer.is_shown(now));
      if self.peers.len() >= MOST_PEERS {
        return None;
      }
    }
    let peer = self.peers.entry(key).or_default();
    peer.route = route.or(peer.route.take());
    peer.touched = now;
    Some(peer)
  }

  /// Seconds the groups to do take at the pace of those done.
  fn left(&self, now: u64) -> Option<u64> {
    let groups = self.groups.as_ref()?;
    let done = groups.iter().filter(|done| **done).count() as u64;
    let to_do = groups.len() as u64 - done;
    (self.running > 0 && done > 0).then(|| (now - self.began) * to_do / done)
  }
}

impl PeerMeters {
  fn is_shown(&self, now: u64) -> bool {
    now.saturating_sub(self.touched) < IDLE.as_secs()
  }
}

/// How much of each run of groups is done, in percent.
fn cells(groups: &[bool]) -> Vec<u8> {
  let run = groups.len().div_ceil(CELLS).max(1);
  groups
    .chunks(run)
    .map(|run| {
      let done = run.iter().filter(|done| **done).count();
      (done * 100 / run.len()) as u8
    })
    .collect()
}

impl TransferBook {
  /// The transfers under way, those `with` one peer when it is given,
  /// without the catalogs that list them, and what `wanted` asks of one.
  fn shown(
    &self,
    wanted: Option<Key>,
    with: Option<PeerId>,
  ) -> (Vec<FileTransfer>, Option<TransferDetails>) {
    let now = self.second(Instant::now());
    let mut transfers = lock(&self.transfers);
    transfers.retain(|_, transfer| transfer.is_shown(now));
    let swarms = lock(&self.swarms);
    let mut torrents: HashMap<Key, Vec<&SwarmMeters>> = HashMap::new();
    for (infohash, (seeded, meters)) in &swarms.seen {
      let Some(content) = swarms.files.get(infohash) else {
        continue;
      };
      let flow = if *seeded {
        Flow::Seeding
      } else if transfers.contains_key(&(*content, Flow::Reading)) {
        Flow::Reading
      } else {
        Flow::Holding
      };
      if !meters.peers.is_empty() || meters.up.rate(now) > 0 {
        torrents.entry((*content, flow)).or_default().push(meters);
      }
    }
    let idle = Transfer::default();
    let mut keys: Vec<Key> = transfers
      .iter()
      .filter(|((_, flow), transfer)| {
        // A round of replication looks at many files that need nothing.
        *flow != Flow::Holding || transfer.down.total > 0
      })
      .map(|(key, _)| *key)
      .collect();
    keys.extend(torrents.keys().filter(|key| !transfers.contains_key(key)));
    let mut details = None;
    let mut shown = Vec::with_capacity(keys.len());
    for key in keys {
      let transfer = transfers.get(&key).unwrap_or(&idle);
      let swarm = torrents.get(&key).map_or(&[][..], Vec::as_slice);
      let sum = |of: fn(&SwarmMeters) -> u64| swarm.iter().map(|meters| of(meters)).sum::<u64>();
      let rate = |of: fn(&SwarmMeters) -> &Meter| -> u64 {
        swarm.iter().map(|meters| of(meters).rate(now)).sum()
      };
      let takes_part = match with {
        Some(PeerId::Node(key)) => transfer
          .peers
          .get(&key)
          .is_some_and(|peer| peer.is_shown(now)),
        Some(PeerId::Address(ip)) => swarm
          .iter()
          .any(|meters| meters.peers.keys().any(|address| address.ip() == ip)),
        None => true,
      };
      if !takes_part {
        continue;
      }
      let nodes = || transfer.peers.iter().filter(|(_, peer)| peer.is_shown(now));
      let file = FileTransfer {
        content: key.0,
        flow: key.1,
        listed: None,
        healing: transfer.healing,
        groups: transfer.groups.as_ref().map(|groups| {
          let done = groups.iter().filter(|done| **done).count();
          (done as u64, groups.len() as u64)
        }),
        // What a swarm sent counts once its range was read and checked.
        received: transfer.down.total,
        sent: transfer.up.total + sum(|meters| meters.up.total),
        down: transfer.down.rate(now).max(rate(|meters| &meters.down)),
        up: transfer.up.rate(now) + rate(|meters| &meters.up),
        left: transfer.left(now),
        peers: nodes().count() as u64 + sum(|meters| meters.peers.len() as u64),
        sources: transfer.sources.keys().cloned().collect(),
      };
      if wanted == Some(key) {
        let nodes = nodes().map(|(key, peer)| TransferPeer {
          public_key: Some(*key),
          route: peer.route.clone(),
          country: None,
          client: None,
          received: peer.down.total,
          sent: peer.up.total,
          down: peer.down.rate(now),
          up: peer.up.rate(now),
        });
        let others = swarm.iter().flat_map(|meters| &meters.peers);
        let others = others.map(|(address, peer)| TransferPeer {
          public_key: None,
          route: Some(Route::Direct(address.ip())),
          country: None,
          client: peer.client.clone(),
          received: peer.down.total,
          sent: peer.up.total,
          down: peer.down.rate(now),
          up: peer.up.rate(now),
        });
        let mut peers: Vec<TransferPeer> = nodes.chain(others).collect();
        peers.sort_by_key(|peer| std::cmp::Reverse(peer.down + peer.up));
        peers.truncate(MOST_PEERS);
        details = Some(TransferDetails {
          transfer: file.clone(),
          peers,
          cells: transfer.groups.as_deref().map(cells).unwrap_or_default(),
        });
      }
      shown.push(file);
    }
    shown.sort_by_key(|file| std::cmp::Reverse(file.down + file.up));
    shown.truncate(LISTED);
    (shown, details)
  }
}

impl TransferBook {
  /// Every peer that took part in a transfer a moment ago.
  fn peers(&self) -> HashMap<PeerId, PeerRates> {
    let now = self.second(Instant::now());
    let mut peers: HashMap<PeerId, PeerRates> = HashMap::new();
    for transfer in lock(&self.transfers).values() {
      for (key, peer) in transfer.peers.iter().filter(|(_, peer)| peer.is_shown(now)) {
        let rates = peers.entry(PeerId::Node(*key)).or_default();
        rates.route = peer.route.clone().or(rates.route.take());
        rates.files += 1;
        rates.down += peer.down.rate(now);
        rates.up += peer.up.rate(now);
      }
    }
    for (_, meters) in lock(&self.swarms).seen.values() {
      for (address, peer) in &meters.peers {
        let rates = peers.entry(PeerId::Address(address.ip())).or_default();
        rates.route = Some(Route::Direct(address.ip()));
        rates.files += 1;
        rates.down += peer.down.rate(now);
        rates.up += peer.up.rate(now);
      }
    }
    peers
  }
}

impl Node {
  /// The files on their way to and from this node, the fastest first, at
  /// most 500; only those a peer takes part in when `with` names one.
  pub fn file_transfers(&self, with: Option<PeerId>) -> Result<Vec<FileTransfer>, NodeError> {
    self.transfers.look(self.bittorrent().swarms());
    let mut transfers = self.transfers.shown(None, with).0;
    for transfer in &mut transfers {
      transfer.listed = self.listed(transfer.content)?;
    }
    Ok(transfers)
  }

  /// The peers this node transfers files with, with their rates.
  pub(super) fn transfer_peers(&self) -> HashMap<PeerId, PeerRates> {
    self.transfers.look(self.bittorrent().swarms());
    self.transfers.peers()
  }

  /// The transfer of `content` for `flow` with its peers; `None` once it
  /// ended.
  pub fn file_transfer(
    &self,
    content: ContentId,
    flow: Flow,
  ) -> Result<Option<TransferDetails>, NodeError> {
    self.transfers.look(self.bittorrent().swarms());
    let Some(mut details) = self.transfers.shown(Some((content, flow)), None).1 else {
      return Ok(None);
    };
    details.transfer.listed = self.listed(content)?;
    let ip_data = self.ip_data();
    for peer in &mut details.peers {
      if let Some(Route::Direct(address)) = peer.route {
        peer.country = ip_data.1.locate(address).country;
      }
    }
    Ok(Some(details))
  }

  /// The first catalog that lists `content`, with its path and size there.
  fn listed(&self, content: ContentId) -> Result<Option<(CatalogId, String, u64)>, NodeError> {
    if let Some(listed) = lock(&self.listed).get(&content) {
      return Ok(Some(listed.clone()));
    }
    for catalog in self.catalogs.known()? {
      if let Some(record) = self.catalogs.record(&catalog, &content)? {
        let listed = (catalog, record.path, record.size);
        let mut known = lock(&self.listed);
        if known.len() >= MOST_FILES {
          known.clear();
        }
        known.insert(content, listed.clone());
        return Ok(Some(listed));
      }
    }
    Ok(None)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_shard_that_took_long_counts_only_its_last_seconds_in_the_rate() {
    let mut meter = Meter::default();
    // 40 MB over 40 seconds are 1 MB in each.
    meter.add(40_000_000, 1, 40);
    assert_eq!((meter.total, meter.rate(40)), (40_000_000, 1_000_000));
    assert_eq!(meter.rate(45), 500_000);
    assert_eq!(meter.rate(60), 0);
  }

  #[test]
  fn a_large_file_has_as_many_cells_as_a_small_one() {
    assert_eq!(cells(&[true, false]), [100, 0]);
    let groups: Vec<bool> = (0..12_000).map(|group| group < 6_075).collect();
    let cells = cells(&groups);
    // 150 groups each, the 41st half done.
    assert_eq!(cells.len(), 80);
    assert_eq!((cells[39], cells[40], cells[41]), (100, 50, 0));
  }

  #[test]
  fn work_that_moved_nothing_leaves_nothing_behind() {
    let book = Arc::new(TransferBook::default());
    let content = ContentId([1; 32]);
    drop(book.begin(content, Flow::Holding, 3));
    assert!(lock(&book.transfers).is_empty());

    let running = book.begin(content, Flow::Holding, 3);
    assert!(book.shown(None, None).0.is_empty());
    book.received(content, Flow::Holding, [2; 32], None, 10, Instant::now());
    running.done(1);
    drop(running);
    let groups = book.shown(None, None).0.first().map(|file| file.groups);
    assert_eq!(groups, Some(Some((1, 3))));
  }

  #[test]
  fn peers_that_ask_for_many_files_do_not_fill_the_memory() {
    let book = TransferBook::default();
    for n in 0..3_000_u32 {
      let content = ContentId(*blake3::hash(&n.to_le_bytes()).as_bytes());
      book.sent(content, [1; 32], None, 10, Instant::now());
    }
    let one = ContentId(*blake3::hash(&0_u32.to_le_bytes()).as_bytes());
    for n in 0..3_000_u32 {
      let peer = *blake3::hash(&n.to_be_bytes()).as_bytes();
      book.sent(one, peer, None, 10, Instant::now());
    }
    assert_eq!(lock(&book.transfers).len(), MOST_FILES);
    let (shown, details) = book.shown(Some((one, Flow::Serving)), None);
    assert_eq!(shown.len(), LISTED);
    let details = details.map(|details| (details.peers.len(), details.transfer.sent));
    // Each peer is asked about on its own, and one that sent for the first
    // file alone takes part in no other.
    let first = PeerId::Node(*blake3::hash(&0_u32.to_be_bytes()).as_bytes());
    assert_eq!(book.shown(None, Some(first)).0.len(), 1);
    assert_eq!(
      book.peers()[&PeerId::Node([1; 32])].files,
      MOST_FILES as u64
    );
    // Every byte counts, also those of peers that are not listed.
    assert_eq!(details, Some((MOST_PEERS, 30_010)));
  }
}
