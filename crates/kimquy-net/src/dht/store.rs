//! Records a node keeps for others: address and holder records, and catalog heads.

use std::collections::HashMap;

use super::records::{AddressRecord, HolderRecord};

/// How long a record stays without being published again, in seconds.
pub(crate) const RECORD_TTL: u64 = 24 * 60 * 60;
/// How far in the future a record's time may be, in seconds, for clock skew.
const MAX_SKEW: u64 = 10 * 60;
/// Holder records kept per catalog. Those of nodes that give the catalog
/// space win over those of nodes that only share what they read, then the
/// newest.
const MAX_HOLDERS: usize = 256;
/// Keys kept in all, so one peer cannot fill the node's memory.
const MAX_KEYS: usize = 100_000;

/// What a DHT value is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueKind {
  /// An address record, under the node's NodeID.
  Address,
  /// Holder records, under the CatalogID.
  Holder,
  /// A catalog head, under the CatalogID; checked and merged by the
  /// [`crate::Provider`].
  Head,
}

impl ValueKind {
  pub(crate) fn name(self) -> &'static str {
    match self {
      Self::Address => "address",
      Self::Holder => "holder",
      Self::Head => "head",
    }
  }

  pub(crate) fn from_name(name: &str) -> Option<Self> {
    match name {
      "address" => Some(Self::Address),
      "holder" => Some(Self::Holder),
      "head" => Some(Self::Head),
      _ => None,
    }
  }
}

/// A holder record, with what decides whether it stays.
struct KeptHolder {
  gives_space: bool,
  time: u64,
  bytes: Vec<u8>,
}

/// Holder records by signer key.
type Holders = HashMap<[u8; 32], KeptHolder>;

#[derive(Default)]
pub(crate) struct RecordStore {
  addresses: HashMap<[u8; 32], (u64, Vec<u8>)>,
  holders: HashMap<[u8; 32], Holders>,
  /// Heads with the local time they were last stored.
  heads: HashMap<[u8; 32], (u64, Vec<u8>)>,
}

/// Whether a record signed at `time` is current at `now`.
pub(crate) fn is_current(time: u64, now: u64) -> bool {
  time <= now + MAX_SKEW && time + RECORD_TTL > now
}

impl RecordStore {
  fn keys(&self) -> usize {
    self.addresses.len() + self.holders.len() + self.heads.len()
  }

  fn has_room(&self, present: bool) -> bool {
    present || self.keys() < MAX_KEYS
  }

  pub(crate) fn put_address(
    &mut self,
    key: [u8; 32],
    record: &AddressRecord,
    bytes: Vec<u8>,
    now: u64,
  ) -> bool {
    let present = self.addresses.contains_key(&key);
    let newer = self
      .addresses
      .get(&key)
      .is_none_or(|(time, _)| record.time > *time);
    if !is_current(record.time, now) || !newer || !self.has_room(present) {
      return false;
    }
    self.addresses.insert(key, (record.time, bytes));
    true
  }

  pub(crate) fn put_holder(&mut self, record: &HolderRecord, bytes: Vec<u8>, now: u64) -> bool {
    let present = self.holders.contains_key(&record.catalog);
    if !is_current(record.time, now) || !self.has_room(present) {
      return false;
    }
    let holders = self.holders.entry(record.catalog).or_default();
    if holders
      .get(&record.public_key)
      .is_some_and(|kept| kept.time >= record.time)
    {
      return false;
    }
    let kept = KeptHolder {
      gives_space: record.capacity > 0,
      time: record.time,
      bytes,
    };
    holders.insert(record.public_key, kept);
    if holders.len() > MAX_HOLDERS {
      let least = holders
        .iter()
        .min_by_key(|(_, kept)| (kept.gives_space, kept.time))
        .map(|(k, _)| *k);
      if let Some(least) = least {
        holders.remove(&least);
      }
    }
    holders.contains_key(&record.public_key)
  }

  pub(crate) fn head(&self, key: &[u8; 32]) -> Option<&[u8]> {
    self.heads.get(key).map(|(_, bytes)| bytes.as_slice())
  }

  pub(crate) fn put_head(&mut self, key: [u8; 32], bytes: Vec<u8>, now: u64) -> bool {
    if !self.has_room(self.heads.contains_key(&key)) {
      return false;
    }
    self.heads.insert(key, (now, bytes));
    true
  }

  pub(crate) fn values(&self, kind: ValueKind, key: &[u8; 32]) -> Vec<Vec<u8>> {
    match kind {
      ValueKind::Address => self
        .addresses
        .get(key)
        .map(|(_, b)| b.clone())
        .into_iter()
        .collect(),
      ValueKind::Holder => self
        .holders
        .get(key)
        .map(|h| h.values().map(|kept| kept.bytes.clone()).collect())
        .unwrap_or_default(),
      ValueKind::Head => self.head(key).map(<[u8]>::to_vec).into_iter().collect(),
    }
  }

  /// Drops records whose time to live has passed.
  pub(crate) fn expire(&mut self, now: u64) {
    self
      .addresses
      .retain(|_, (time, _)| *time + RECORD_TTL > now);
    for holders in self.holders.values_mut() {
      holders.retain(|_, kept| kept.time + RECORD_TTL > now);
    }
    self.holders.retain(|_, holders| !holders.is_empty());
    self.heads.retain(|_, (time, _)| *time + RECORD_TTL > now);
  }
}
