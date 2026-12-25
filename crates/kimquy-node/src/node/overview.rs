//! What the node does, at a glance: its catalogs with the space they take,
//! and what happened lately. It is answered from this machine alone, where
//! [`Node::status`] asks every holder.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::Mutex;

use kimquy_catalog::{BlockEntry, CatalogId, CatalogKind, DirectoryEntry, Record};
use kimquy_store::Owner;
use tokio::sync::watch;

use super::{Alert, Node, Upkeep, now};
use crate::{NodeError, lock};

/// Events the node remembers, the newest last.
const EVENTS_KEPT: usize = 200;

/// One catalog the node follows or publishes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogOverview {
  /// The catalog.
  pub catalog: CatalogId,
  /// Its name; empty until the node has its header.
  pub name: String,
  /// What it lists; `None` until the node has its header.
  pub kind: Option<CatalogKind>,
  /// Its entries.
  pub entries: u64,
  /// `storage.quota`: bytes the node gives it.
  pub quota: u64,
  /// Files that wait for the operator's approval.
  pub waiting: u64,
  /// Bytes the node holds of it.
  pub used: u64,
  /// Files the node holds shards of, or keeps whole.
  pub files_held: u64,
  /// Whether this node signs it.
  pub published: bool,
  /// Whether the configuration file follows it.
  pub followed: bool,
}

/// Something that happened on the node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
  /// When, in seconds since the Unix epoch.
  pub time: u64,
  /// The catalog it concerns.
  pub catalog: Option<CatalogId>,
  /// What happened.
  pub event: Event,
}

/// What an [`Activity`] is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
  /// Shards fetched for the network.
  Fetched(u64),
  /// Shards rebuilt because no holder had them.
  Rebuilt(u64),
  /// Files released because the catalog no longer lists them.
  Released(u64),
  /// Files published.
  Published(u64),
  /// Holders that failed their audits.
  HoldersLost(u64),
  /// A problem started.
  Trouble(String),
  /// Every problem of the catalog ended.
  Recovered,
}

/// The node at a glance.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Overview {
  /// The node's public key.
  pub public_key: [u8; 32],
  /// Its invite, once peers can reach it.
  pub invite: Option<String>,
  /// Nodes it knows in the DHT.
  pub contacts: u64,
  /// Those of them its IP data places, by ISO 3166-1 alpha-2 country code,
  /// from their direct addresses; empty without IP data.
  pub contact_countries: BTreeMap<String, u64>,
  /// Holders that pass its audits.
  pub proven: u64,
  /// The catalogs it follows or publishes.
  pub catalogs: Vec<CatalogOverview>,
  /// What happened, the newest first.
  pub activity: Vec<Activity>,
  /// The catalogs it publishes that are short of holders, as last checked.
  pub weak: Vec<Alert>,
  /// The newest release, when it is newer than the node's program.
  pub newer_release: Option<String>,
}

/// The node's memory of what happened since it started.
#[derive(Default)]
pub(super) struct ActivityLog {
  events: Mutex<VecDeque<Activity>>,
  troubles: Mutex<BTreeSet<(CatalogId, String)>>,
  /// What the last scan of each publish folder found.
  folders: Mutex<BTreeMap<PathBuf, FolderState>>,
  /// Counts what changed, for interfaces that show it.
  changes: watch::Sender<u64>,
}

/// What an operator may want to act on in a publish folder.
#[derive(PartialEq, Eq, Clone, Default)]
struct FolderState {
  error: Option<String>,
  pending: u64,
  left: u64,
  skipped: u64,
}

impl Event {
  /// Writes the event to the logs.
  fn log(&self, catalog: Option<CatalogId>) {
    let catalog = catalog.map(tracing::field::display);
    match self {
      Self::Fetched(shards) => tracing::info!(catalog, shards, "Fetched shards to hold"),
      Self::Rebuilt(shards) => tracing::info!(catalog, shards, "Rebuilt lost shards"),
      Self::Released(files) => tracing::info!(catalog, files, "Released files"),
      Self::Published(files) => tracing::info!(catalog, files, "Published files"),
      Self::HoldersLost(holders) => tracing::warn!(catalog, holders, "Holders failed audits"),
      Self::Trouble(reason) => tracing::warn!(catalog, reason, "A problem started"),
      Self::Recovered => tracing::info!(catalog, "Every problem ended"),
    }
  }
}

impl ActivityLog {
  pub(super) fn add(&self, catalog: Option<CatalogId>, event: Event) {
    event.log(catalog);
    let mut events = lock(&self.events);
    if events.len() >= EVENTS_KEPT {
      events.pop_front();
    }
    events.push_back(Activity {
      time: now(),
      catalog,
      event,
    });
    drop(events);
    self.touch();
  }

  /// Tells the interfaces that something they show may have changed.
  pub(super) fn touch(&self) {
    self
      .changes
      .send_modify(|count| *count = count.wrapping_add(1));
  }

  /// Adds what a round of upkeep did. A problem that lasts is told once.
  pub(super) fn round(&self, report: &Upkeep) {
    let add = |catalog: CatalogId, count: usize, event: fn(u64) -> Event| {
      if count > 0 {
        self.add(Some(catalog), event(count as u64));
      }
    };
    for folder in &report.folders {
      add(
        folder.catalog,
        folder.published.total as usize,
        Event::Published,
      );
    }
    for (catalog, done) in &report.replicated {
      add(*catalog, done.fetched, Event::Fetched);
      add(*catalog, done.rebuilt + done.from_sources, Event::Rebuilt);
      add(*catalog, done.released, Event::Released);
    }
    for (catalog, audits) in &report.audits {
      add(*catalog, audits.lost, Event::HoldersLost);
    }
    let mut found: BTreeSet<(CatalogId, String)> = report.failed.iter().cloned().collect();
    for (catalog, done) in &report.replicated {
      if done.over_quota > 0 {
        let reason = "its storage.quota is used up, so assigned shards are left out";
        found.insert((*catalog, reason.into()));
      }
    }
    let mut known = lock(&self.troubles);
    for (catalog, reason) in found.difference(&known) {
      self.add(Some(*catalog), Event::Trouble(reason.clone()));
    }
    let troubled = |set: &BTreeSet<(CatalogId, String)>| -> BTreeSet<CatalogId> {
      set.iter().map(|(catalog, _)| *catalog).collect()
    };
    for catalog in troubled(&known).difference(&troubled(&found)) {
      self.add(Some(*catalog), Event::Recovered);
    }
    *known = found;
    self.log_folders(report);
    for (catalog, files) in report.waiting.iter().filter(|(_, files)| *files > 0) {
      tracing::warn!(%catalog, files, "Files wait for your approval: kimquy catalog review {catalog}");
    }
    for alert in &report.alerts {
      let catalog = alert.catalog;
      tracing::warn!(
        %catalog,
        holders = alert.holders,
        needed = alert.needed,
        below_target = alert.below_target,
        needs_source = alert.needs_source,
        "The catalog is short of holders: kimquy catalog status {catalog}"
      );
    }
  }

  /// Logs the publish folders whose state differs from the scan before.
  fn log_folders(&self, report: &Upkeep) {
    let mut known = lock(&self.folders);
    let mut found = BTreeMap::new();
    for folder in &report.folders {
      let state = FolderState {
        error: folder.error.clone(),
        pending: folder.pending.total,
        left: folder.left.total,
        skipped: folder.skipped.total,
      };
      if known.get(&folder.path).cloned().unwrap_or_default() != state {
        let path = folder.path.display();
        match &state.error {
          Some(error) => tracing::warn!(folder = %path, error, "A publish folder was not scanned"),
          None => tracing::info!(
            folder = %path,
            without_license = state.pending,
            left = state.left,
            skipped = state.skipped,
            "A publish folder changed: kimquy folder status"
          ),
        }
      }
      found.insert(folder.path.clone(), state);
    }
    *known = found;
  }
}

impl Node {
  /// The node at a glance, without asking any peer.
  pub fn overview(&self) -> Result<Overview, NodeError> {
    let followed = self.config().subscriptions();
    let mut catalogs = Vec::new();
    for catalog in self.held()? {
      let quota = self.config().quota(catalog)?;
      let owner = Owner(catalog.0);
      let files_held = self
        .store
        .owned_by(owner)
        .map_err(|e| NodeError::Unavailable(e.to_string()))?
        .len() as u64;
      let header = match self.catalogs.head(&catalog)? {
        Some(head) => Some(head.verify()?.0.header),
        None => None,
      };
      let count = match header.as_ref().map(|header| header.kind) {
        Some(CatalogKind::Content) => self.entries::<Record>(catalog),
        Some(CatalogKind::Directory) => self.entries::<DirectoryEntry>(catalog),
        Some(CatalogKind::Blocklist) => self.entries::<BlockEntry>(catalog),
        None => 0,
      };
      catalogs.push(CatalogOverview {
        catalog,
        name: header.as_ref().map(|h| h.name.clone()).unwrap_or_default(),
        kind: header.map(|h| h.kind),
        entries: count,
        quota,
        waiting: self
          .updates
          .waiting(&self.config(), catalog)
          .map_or(0, |waiting| waiting.total),
        used: self.used(owner, true)?,
        files_held,
        published: self.publisher.signs(catalog),
        followed: followed.contains(&catalog),
      });
    }
    Ok(Overview {
      public_key: self.network.public_key(),
      invite: self.network.invite().ok(),
      contacts: self.network.dht().contacts() as u64,
      contact_countries: self.contact_countries(),
      proven: lock(&self.standing).all_proven().len() as u64,
      catalogs,
      activity: lock(&self.activity.events).iter().rev().cloned().collect(),
      weak: lock(&self.weak).values().cloned().collect(),
      newer_release: self.newer_release(),
    })
  }

  /// The DHT contacts the node's IP data places, by country. A relay-only
  /// contact shows no address of its own, so it is left out.
  fn contact_countries(&self) -> BTreeMap<String, u64> {
    let ip_data = self.ip_data();
    let mut countries = BTreeMap::new();
    if !ip_data.1.is_some() {
      return countries;
    }
    for record in self.network.dht().snapshot() {
      let location = ip_data.1.locate_any(record.addrs.iter().map(|a| a.ip()));
      if let Some(country) = location.country {
        *countries.entry(country).or_default() += 1;
      }
    }
    countries
  }

  /// Changes each time the node did something that an interface shows. It ends
  /// with the node.
  pub fn changes(&self) -> watch::Receiver<u64> {
    self.activity.changes.subscribe()
  }

  /// Tells the interfaces that a command changed something.
  pub(crate) fn touch(&self) {
    self.activity.touch();
  }

  /// Remembers a file a command published.
  pub(crate) fn published_file(&self, catalog: CatalogId) {
    self.activity.add(Some(catalog), Event::Published(1));
  }

  /// The entries of a catalog whose trees the node has; 0 until it does.
  fn entries<E: kimquy_catalog::Entry>(&self, catalog: CatalogId) -> u64 {
    match self.catalogs.view::<E>(&catalog) {
      Ok(Some((_, view))) => view.len() as u64,
      _ => 0,
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::node::Replication;

  #[test]
  fn a_problem_is_told_when_it_starts_and_when_it_ends() {
    let (away, full) = (CatalogId([1; 32]), CatalogId([2; 32]));
    let failing = Upkeep {
      failed: vec![(away, "no holder answered".into())],
      replicated: vec![(
        full,
        Replication {
          over_quota: 3,
          ..Replication::default()
        },
      )],
      ..Upkeep::default()
    };
    let log = ActivityLog::default();
    let told = |report: &Upkeep| {
      let before = lock(&log.events).len();
      log.round(report);
      let events = lock(&log.events);
      let new = events.iter().skip(before);
      new
        .map(|a| (a.catalog, matches!(a.event, Event::Trouble(_))))
        .collect::<Vec<_>>()
    };
    assert_eq!(told(&failing), [(Some(away), true), (Some(full), true)]);
    assert_eq!(told(&failing), []);
    assert_eq!(
      told(&Upkeep::default()),
      [(Some(away), false), (Some(full), false)]
    );
    assert_eq!(told(&Upkeep::default()), []);
  }
}
