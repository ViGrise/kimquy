//! Values a DHT node keeps for others: address records, holder records and
//! catalog heads, each until it expires.
//!
//! Anyone may send values, so what one sender can take is bounded: by a quota
//! for each network range or relay that values come from, and by a bound on
//! everything, past which the values farthest from this node go first.

use std::collections::HashMap;

use super::records::{AddressRecord, HolderRecord, NodeId};

/// How long a record stays valid after it was signed, in seconds.
pub(crate) const RECORD_TTL: u64 = 24 * 60 * 60;
/// How far in the future a record's time may be, in seconds, for clock skew.
const MAX_SKEW: u64 = 10 * 60;
/// Holder records kept per catalog.
const MAX_HOLDERS: usize = 256;
/// Records kept in all, and the bytes they take together.
const MOST: Usage = Usage {
  records: 200_000,
  bytes: 256 << 20,
};
/// What one network range may take of that.
const FROM_RANGE: Usage = Usage {
  records: 4096,
  bytes: 32 << 20,
};
/// What the nodes behind one relay may take together.
const FROM_RELAY: Usage = Usage {
  records: 32_768,
  bytes: 128 << 20,
};
/// The part of all records that goes at once when there is no room, so the
/// farthest ones are not looked for with each new record.
const MAKE_ROOM: usize = 50;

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

/// Where a value came from, as far as quotas go.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Origin {
  /// This node, or any node of a private network. Has no quota.
  Trusted,
  /// A network range, as the routing table tells ranges apart.
  Range(String),
  /// The nodes behind the relay at this URL.
  Relay(String),
}

impl Origin {
  fn quota(&self) -> Usage {
    match self {
      Self::Trusted => MOST,
      Self::Range(_) => FROM_RANGE,
      Self::Relay(_) => FROM_RELAY,
    }
  }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Usage {
  records: usize,
  bytes: usize,
}

impl Usage {
  fn fits(self, bytes: usize, most: Self) -> bool {
    self.records < most.records && self.bytes + bytes <= most.bytes
  }

  fn add(&mut self, bytes: usize) {
    self.records += 1;
    self.bytes += bytes;
  }

  fn remove(&mut self, bytes: usize) {
    self.records = self.records.saturating_sub(1);
    self.bytes = self.bytes.saturating_sub(bytes);
  }
}

struct Kept {
  /// When the record was signed, or a head stored.
  time: u64,
  /// Since when this node has had a record of this signer here.
  since: u64,
  /// Whether a holder gives the catalog space.
  gives_space: bool,
  origin: Origin,
  bytes: Vec<u8>,
}

/// A value's place: its kind and key, and for a holder record its signer.
type Place = (ValueKind, [u8; 32], [u8; 32]);

/// The signer part of a place where a key has one value.
const ONLY: [u8; 32] = [0; 32];

pub(crate) struct RecordStore {
  own: NodeId,
  /// Records by kind and key, and there by signer.
  values: HashMap<(ValueKind, [u8; 32]), HashMap<[u8; 32], Kept>>,
  all: Usage,
  by_origin: HashMap<Origin, Usage>,
}

/// Whether a record signed at `time` is current at `now`.
pub(crate) fn is_current(time: u64, now: u64) -> bool {
  time <= now + MAX_SKEW && time + RECORD_TTL > now
}

impl RecordStore {
  pub(crate) fn new(own: NodeId) -> Self {
    Self {
      own,
      values: HashMap::new(),
      all: Usage::default(),
      by_origin: HashMap::new(),
    }
  }

  fn get(&self, (kind, key, signer): &Place) -> Option<&Kept> {
    self.values.get(&(*kind, *key))?.get(signer)
  }

  fn take(&mut self, (kind, key, signer): &Place) -> Option<Kept> {
    let there = self.values.get_mut(&(*kind, *key))?;
    let kept = there.remove(signer)?;
    if there.is_empty() {
      self.values.remove(&(*kind, *key));
    }
    self.all.remove(kept.bytes.len());
    if let Some(usage) = self.by_origin.get_mut(&kept.origin) {
      usage.remove(kept.bytes.len());
      if usage.records == 0 {
        self.by_origin.remove(&kept.origin);
      }
    }
    Some(kept)
  }

  fn insert(&mut self, (kind, key, signer): Place, kept: Kept) {
    let bytes = kept.bytes.len();
    self.all.add(bytes);
    self
      .by_origin
      .entry(kept.origin.clone())
      .or_default()
      .add(bytes);
    self
      .values
      .entry((kind, key))
      .or_default()
      .insert(signer, kept);
  }

  /// Puts `kept` in its place, in place of the value there. Returns whether
  /// it stayed.
  fn put(&mut self, place: Place, mut kept: Kept) -> bool {
    let earlier = self.take(&place);
    if let Some(earlier) = &earlier {
      kept.since = earlier.since;
    }
    let used = self.by_origin.get(&kept.origin).copied();
    if !used
      .unwrap_or_default()
      .fits(kept.bytes.len(), kept.origin.quota())
    {
      if let Some(earlier) = earlier {
        self.insert(place, earlier);
      }
      return false;
    }
    if !self.all.fits(kept.bytes.len(), MOST) {
      self.make_room();
    }
    self.insert(place, kept);
    true
  }

  /// Drops the values under the keys farthest from this node, which others
  /// keep closer to them.
  fn make_room(&mut self) {
    let mut keys: Vec<_> = self.values.keys().copied().collect();
    keys.sort_by_cached_key(|(_, key)| std::cmp::Reverse(self.own.distance(&NodeId(*key))));
    let goal = Usage {
      records: self.all.records - self.all.records / MAKE_ROOM,
      bytes: self.all.bytes - self.all.bytes / MAKE_ROOM,
    };
    for (kind, key) in keys {
      if self.all.records <= goal.records && self.all.bytes <= goal.bytes {
        break;
      }
      let signers: Vec<_> = self
        .values
        .get(&(kind, key))
        .map(|there| there.keys().copied().collect())
        .unwrap_or_default();
      for signer in signers {
        self.take(&(kind, key, signer));
      }
    }
  }

  pub(crate) fn put_address(
    &mut self,
    key: [u8; 32],
    record: &AddressRecord,
    bytes: Vec<u8>,
    origin: Origin,
    now: u64,
  ) -> bool {
    let place = (ValueKind::Address, key, ONLY);
    let newer = self.get(&place).is_none_or(|kept| record.time > kept.time);
    if !is_current(record.time, now) || !newer {
      return false;
    }
    self.put(
      place,
      Kept {
        time: record.time,
        since: now,
        gives_space: false,
        origin,
        bytes,
      },
    )
  }

  /// Keeps a holder record. Of too many for one catalog, those that give no
  /// space go first, then those of the range or relay that has the most, and
  /// of them the one that came last. So one party with many keys takes the
  /// places of its own keys, and holders that were there before it stay.
  pub(crate) fn put_holder(
    &mut self,
    record: &HolderRecord,
    bytes: Vec<u8>,
    origin: Origin,
    now: u64,
  ) -> bool {
    let place = (ValueKind::Holder, record.catalog, record.public_key);
    let newer = self.get(&place).is_none_or(|kept| record.time > kept.time);
    if !is_current(record.time, now) || !newer {
      return false;
    }
    let kept = Kept {
      time: record.time,
      since: now,
      gives_space: record.capacity > 0,
      origin,
      bytes,
    };
    if !self.put(place, kept) {
      return false;
    }
    let least = self
      .values
      .get(&(ValueKind::Holder, record.catalog))
      .filter(|holders| holders.len() > MAX_HOLDERS)
      .and_then(|holders| {
        let mut crowd: HashMap<&Origin, usize> = HashMap::new();
        for kept in holders
          .values()
          .filter(|kept| kept.origin != Origin::Trusted)
        {
          *crowd.entry(&kept.origin).or_default() += 1;
        }
        let rank = |signer: &[u8; 32], kept: &Kept| {
          let many = crowd.get(&kept.origin).copied().unwrap_or_default();
          (!kept.gives_space, many, kept.since, *signer)
        };
        let last = holders
          .iter()
          .max_by_key(|(signer, kept)| rank(signer, kept));
        last.map(|(signer, _)| *signer)
      });
    if let Some(least) = least {
      self.take(&(ValueKind::Holder, record.catalog, least));
      return least != record.public_key;
    }
    true
  }

  pub(crate) fn head(&self, key: &[u8; 32]) -> Option<&[u8]> {
    let kept = self.get(&(ValueKind::Head, *key, ONLY))?;
    Some(&kept.bytes)
  }

  pub(crate) fn put_head(
    &mut self,
    key: [u8; 32],
    bytes: Vec<u8>,
    origin: Origin,
    now: u64,
  ) -> bool {
    self.put(
      (ValueKind::Head, key, ONLY),
      Kept {
        time: now,
        since: now,
        gives_space: false,
        origin,
        bytes,
      },
    )
  }

  pub(crate) fn values(&self, kind: ValueKind, key: &[u8; 32]) -> Vec<Vec<u8>> {
    self
      .values
      .get(&(kind, *key))
      .map(|there| there.values().map(|kept| kept.bytes.clone()).collect())
      .unwrap_or_default()
  }

  /// Drops records whose time to live has passed.
  pub(crate) fn expire(&mut self, now: u64) {
    let old: Vec<Place> = self
      .values
      .iter()
      .flat_map(|((kind, key), there)| {
        there
          .iter()
          .filter(|(_, kept)| kept.time + RECORD_TTL <= now)
          .map(|(signer, _)| (*kind, *key, *signer))
      })
      .collect();
    for place in old {
      self.take(&place);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::NetError;
  use iroh::SecretKey;

  const NOW: u64 = 1_800_000_000;

  fn holder(n: u32, catalog: [u8; 32], time: u64) -> Result<HolderRecord, NetError> {
    let mut key = [7; 32];
    key[..4].copy_from_slice(&n.to_le_bytes());
    HolderRecord::sign(
      &SecretKey::from_bytes(&key),
      0,
      catalog,
      1 << 40,
      None,
      None,
      time,
    )
  }

  #[test]
  fn many_keys_of_one_party_hide_no_other_holder() -> Result<(), NetError> {
    let mut store = RecordStore::new(NodeId([0; 32]));
    let catalog = [9; 32];
    let honest = (0..10)
      .map(|n| holder(n, catalog, NOW))
      .collect::<Result<Vec<_>, _>>()?;
    for (n, record) in honest.iter().enumerate() {
      let origin = Origin::Range(format!("v4:203.0.{n}"));
      assert!(store.put_holder(record, vec![0; 200], origin, NOW));
    }
    // As new as the rules allow, and more than there are places.
    for n in 1000..1400 {
      let record = holder(n, catalog, NOW + 590)?;
      let origin = Origin::Range("v4:198.51.100".into());
      store.put_holder(&record, vec![0; 200], origin, NOW + 1);
    }
    for (n, record) in honest.iter().enumerate() {
      let place = (ValueKind::Holder, catalog, record.public_key);
      assert!(store.get(&place).is_some(), "holder {n} was pushed out");
    }
    assert_eq!(store.values(ValueKind::Holder, &catalog).len(), MAX_HOLDERS);
    Ok(())
  }

  #[test]
  fn one_range_cannot_fill_the_store() -> Result<(), NetError> {
    let mut store = RecordStore::new(NodeId([0; 32]));
    let from = |range: &str| Origin::Range(range.into());
    let key = |n: usize| *blake3::hash(&n.to_le_bytes()).as_bytes();
    let taken = (0..FROM_RANGE.records + 100)
      .filter(|n| store.put_head(key(*n), vec![0; 10], from("v4:198.51.100"), NOW))
      .count();
    assert_eq!(taken, FROM_RANGE.records);
    assert!(store.put_head([1; 32], vec![0; 10], from("v4:203.0.113"), NOW));
    // Large values count by their size.
    let large = || vec![0; 1 << 20];
    let taken = (0..100)
      .filter(|n| store.put_head(key(1 << 20 | n), large(), from("v4:192.0.2"), NOW))
      .count();
    assert_eq!(taken, 32);
    store.expire(NOW + RECORD_TTL);
    assert_eq!((store.all, store.by_origin.len()), (Usage::default(), 0));
    Ok(())
  }

  #[test]
  fn a_full_store_keeps_what_is_near() {
    let mut store = RecordStore::new(NodeId([0; 32]));
    let mut near = [0; 32];
    near[31] = 1;
    let from = |n: usize| Origin::Range(format!("{}", n / 1000));
    store.put_head(near, vec![0; 10], from(0), NOW);
    for n in 0..MOST.records + 10 {
      let mut key = *blake3::hash(&n.to_le_bytes()).as_bytes();
      key[0] |= 0x80;
      store.put_head(key, vec![0; 10], from(n), NOW);
    }
    assert!(store.all.records <= MOST.records);
    assert!(store.head(&near).is_some());
  }
}
