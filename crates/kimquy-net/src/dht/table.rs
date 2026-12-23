//! The Kademlia routing table: one bucket per shared-prefix length.

use std::net::IpAddr;

use super::K;
use super::records::{AddressRecord, NodeId};

struct Contact {
  record: AddressRecord,
  /// The IP range or relay the contact counts against.
  range: String,
}

#[derive(Default)]
struct Bucket {
  /// Least recently seen first.
  contacts: Vec<Contact>,
  /// Nodes that did not fit, newest last; they replace contacts that fail.
  replacements: Vec<Contact>,
}

impl Bucket {
  /// Whether another contact of `range` may join.
  fn room_for(&self, range: &str, per_range: usize) -> bool {
    self.contacts.iter().filter(|c| c.range == range).count() < per_range
  }
}

pub(crate) struct RoutingTable {
  own: NodeId,
  /// Contacts a bucket keeps from one IP range (/24 for IPv4, /48 for IPv6)
  /// or behind one relay, so one network or relay cannot fill a bucket.
  per_range: usize,
  /// Whether the addresses in records tell contacts apart. Elsewhere anyone
  /// may claim any address.
  private_network: bool,
  buckets: Vec<Bucket>,
}

impl RoutingTable {
  pub(crate) fn new(own: NodeId, per_range: usize, private_network: bool) -> Self {
    Self {
      own,
      per_range,
      private_network,
      buckets: (0..256).map(|_| Bucket::default()).collect(),
    }
  }

  /// Adds or refreshes a verified contact, whose packets come from `seen_at`
  /// when it connects directly. A full bucket keeps its old contacts, which
  /// have proved to stay online, and files the new one as a replacement.
  pub(crate) fn insert(&mut self, record: AddressRecord, seen_at: Option<IpAddr>) {
    let node = record.node_id();
    let range = self.range_of(&record, seen_at);
    let Some(index) = self.own.bucket_of(&node) else {
      return;
    };
    let bucket = &mut self.buckets[index];
    if let Some(pos) = bucket
      .contacts
      .iter()
      .position(|c| c.record.node_id() == node)
    {
      let mut current = bucket.contacts.remove(pos);
      if record.time >= current.record.time {
        current.record = record;
      }
      // A contact that comes through a relay for a while keeps its range.
      if seen_at.is_some() {
        current.range = range;
      }
      // One that moved to a range without room leaves.
      if bucket.room_for(&current.range, self.per_range) {
        bucket.contacts.push(current);
      }
      return;
    }
    if !bucket.room_for(&range, self.per_range) {
      return;
    }
    if bucket.contacts.len() < K {
      bucket.contacts.push(Contact { record, range });
      return;
    }
    bucket.replacements.retain(|c| c.record.node_id() != node);
    bucket.replacements.push(Contact { record, range });
    if bucket.replacements.len() > K {
      bucket.replacements.remove(0);
    }
  }

  /// Drops a node that failed to answer. When it was a contact, the newest
  /// replacement that fits the range limit takes its place.
  pub(crate) fn remove(&mut self, node: &NodeId) {
    let Some(index) = self.own.bucket_of(node) else {
      return;
    };
    let bucket = &mut self.buckets[index];
    let before = bucket.contacts.len();
    bucket.contacts.retain(|c| c.record.node_id() != *node);
    let was_contact = bucket.contacts.len() < before;
    bucket.replacements.retain(|c| c.record.node_id() != *node);
    while was_contact && let Some(candidate) = bucket.replacements.pop() {
      if bucket.room_for(&candidate.range, self.per_range) {
        bucket.contacts.push(candidate);
        break;
      }
    }
  }

  /// The contact for `node`, if known.
  pub(crate) fn get(&self, node: &NodeId) -> Option<&AddressRecord> {
    let index = self.own.bucket_of(node)?;
    self.buckets[index]
      .contacts
      .iter()
      .map(|c| &c.record)
      .find(|record| record.node_id() == *node)
  }

  /// Up to `n` known contacts closest to `target`.
  pub(crate) fn closest(&self, target: &NodeId, n: usize) -> Vec<AddressRecord> {
    let mut all: Vec<_> = self.records().collect();
    all.sort_by_cached_key(|record| record.node_id().distance(target));
    all.into_iter().take(n).cloned().collect()
  }

  /// Every contact, newest address record first.
  pub(crate) fn snapshot(&self) -> Vec<AddressRecord> {
    let mut all: Vec<_> = self.records().collect();
    all.sort_by_key(|record| std::cmp::Reverse(record.time));
    all.into_iter().cloned().collect()
  }

  pub(crate) fn len(&self) -> usize {
    self.buckets.iter().map(|b| b.contacts.len()).sum()
  }

  fn records(&self) -> impl Iterator<Item = &AddressRecord> {
    let contacts = self.buckets.iter().flat_map(|bucket| &bucket.contacts);
    contacts.map(|contact| &contact.record)
  }

  /// The IP range or relay a contact counts against: where its packets come
  /// from. While they come through a relay nothing proves the addresses in its
  /// record, so they count on a private network alone.
  fn range_of(&self, record: &AddressRecord, seen_at: Option<IpAddr>) -> String {
    let listed = record.addrs.first().filter(|_| self.private_network);
    let ip = seen_at.or(listed.map(|addr| addr.ip()));
    match ip {
      Some(ip) => ip_range(ip),
      None => format!("relay:{}", record.relay.as_deref().unwrap_or_default()),
    }
  }
}

/// The range one network usually has: a /24 of IPv4 and a /48 of IPv6.
pub(super) fn ip_range(ip: IpAddr) -> String {
  match ip.to_canonical() {
    IpAddr::V4(ip) => {
      let [a, b, c, _] = ip.octets();
      format!("v4:{a}.{b}.{c}")
    }
    IpAddr::V6(ip) => {
      let s = ip.segments();
      format!("v6:{:x}:{:x}:{:x}", s[0], s[1], s[2])
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::NetError;
  use iroh::SecretKey;

  /// A contact whose key is derived from `group` and `seed`, so groups never share a node.
  fn contact(group: u8, seed: u8, ip: [u8; 4]) -> Result<AddressRecord, NetError> {
    let addr = std::net::SocketAddr::from((ip, 4433));
    let mut key = [seed; 32];
    key[0] = group;
    AddressRecord::sign(&SecretKey::from_bytes(&key), 0, None, vec![addr], 1)
  }

  #[test]
  fn one_ip_range_cannot_fill_a_bucket() -> Result<(), NetError> {
    // Every contact shares no prefix with this ID's complement, so all fall in bucket 0.
    let mut table = RoutingTable::new(NodeId([0; 32]), 2, true);
    let far: Vec<AddressRecord> = (1..=255u8)
      .map(|seed| contact(0, seed, [203, 0, 113, seed]))
      .collect::<Result<Vec<_>, _>>()?
      .into_iter()
      .filter(|c| c.node_id().0[0] >= 0x80)
      .collect();
    for record in &far {
      table.insert(record.clone(), None);
    }
    assert_eq!(table.len(), 2, "one /24 holds two places in a bucket");

    let elsewhere = (1..=255u8)
      .map(|seed| contact(1, seed, [198, 51, seed, 1]))
      .collect::<Result<Vec<_>, _>>()?
      .into_iter()
      .find(|c| c.node_id().0[0] >= 0x80)
      .ok_or(NetError::Protocol("no far contact".into()))?;
    table.insert(elsewhere, None);
    assert_eq!(table.len(), 3);
    Ok(())
  }

  #[test]
  fn contacts_count_by_the_address_they_are_seen_at() -> Result<(), NetError> {
    let far = |group| -> Result<Vec<AddressRecord>, NetError> {
      let all = (1..=255u8).map(|seed| contact(group, seed, [10, group, seed, 1]));
      let all = all.collect::<Result<Vec<_>, _>>()?.into_iter();
      Ok(all.filter(|c| c.node_id().0[0] >= 0x80).take(5).collect())
    };
    let mut table = RoutingTable::new(NodeId([0; 32]), 2, false);
    for record in far(2)? {
      table.insert(record, None);
    }
    assert_eq!(table.len(), 2, "a claimed address sets nobody apart");
    for (n, record) in far(3)?.into_iter().enumerate() {
      table.insert(record, Some(IpAddr::from([203, 0, n as u8, 7])));
    }
    assert_eq!(table.len(), 7, "homes behind one relay are seen apart");
    for record in far(3)? {
      table.insert(record.clone(), None);
      assert!(table.get(&record.node_id()).is_some(), "a relayed refresh");
    }
    for record in far(3)? {
      table.insert(record, Some(IpAddr::from([198, 51, 100, 7])));
    }
    assert_eq!(table.len(), 4, "contacts that moved to one range share it");
    Ok(())
  }
}
