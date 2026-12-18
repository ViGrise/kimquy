//! The Kademlia routing table: one bucket per shared-prefix length.

use std::net::IpAddr;

use super::K;
use super::records::{AddressRecord, NodeId};

#[derive(Default)]
struct Bucket {
  /// Least recently seen first.
  contacts: Vec<AddressRecord>,
  /// Nodes that did not fit, newest last; they replace contacts that fail.
  replacements: Vec<AddressRecord>,
}

pub(crate) struct RoutingTable {
  own: NodeId,
  /// Contacts a bucket keeps from one IP range (/24 for IPv4, /48 for IPv6)
  /// or behind one relay, so one network or relay cannot fill a bucket.
  per_range: usize,
  buckets: Vec<Bucket>,
}

impl RoutingTable {
  pub(crate) fn new(own: NodeId, per_range: usize) -> Self {
    Self {
      own,
      per_range,
      buckets: (0..256).map(|_| Bucket::default()).collect(),
    }
  }

  /// Adds or refreshes a verified contact. A full bucket keeps its old
  /// contacts, which have proved to stay online, and files the new one as a
  /// replacement.
  pub(crate) fn insert(&mut self, record: AddressRecord) {
    let node = record.node_id();
    let Some(index) = self.own.bucket_of(&node) else {
      return;
    };
    let bucket = &mut self.buckets[index];
    if let Some(pos) = bucket.contacts.iter().position(|c| c.node_id() == node) {
      let mut current = bucket.contacts.remove(pos);
      if record.time >= current.time {
        current = record;
      }
      bucket.contacts.push(current);
      return;
    }
    let range = range_of(&record);
    if bucket
      .contacts
      .iter()
      .filter(|c| range_of(c) == range)
      .count()
      >= self.per_range
    {
      return;
    }
    if bucket.contacts.len() < K {
      bucket.contacts.push(record);
      return;
    }
    bucket.replacements.retain(|c| c.node_id() != node);
    bucket.replacements.push(record);
    if bucket.replacements.len() > K {
      bucket.replacements.remove(0);
    }
  }

  /// Drops a contact that failed to answer and promotes the newest replacement
  /// that fits the range limit.
  pub(crate) fn remove(&mut self, node: &NodeId) {
    let Some(index) = self.own.bucket_of(node) else {
      return;
    };
    let bucket = &mut self.buckets[index];
    bucket.contacts.retain(|c| c.node_id() != *node);
    bucket.replacements.retain(|c| c.node_id() != *node);
    while let Some(candidate) = bucket.replacements.pop() {
      let range = range_of(&candidate);
      if bucket
        .contacts
        .iter()
        .filter(|c| range_of(c) == range)
        .count()
        < self.per_range
      {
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
      .find(|c| c.node_id() == *node)
  }

  /// Up to `n` known contacts closest to `target`.
  pub(crate) fn closest(&self, target: &NodeId, n: usize) -> Vec<AddressRecord> {
    let mut all: Vec<&AddressRecord> = self.buckets.iter().flat_map(|b| &b.contacts).collect();
    all.sort_by_cached_key(|c| c.node_id().distance(target));
    all.into_iter().take(n).cloned().collect()
  }

  /// Every contact, newest address record first.
  pub(crate) fn snapshot(&self) -> Vec<AddressRecord> {
    let mut all: Vec<&AddressRecord> = self.buckets.iter().flat_map(|b| &b.contacts).collect();
    all.sort_by_key(|c| std::cmp::Reverse(c.time));
    all.into_iter().cloned().collect()
  }

  pub(crate) fn len(&self) -> usize {
    self.buckets.iter().map(|b| b.contacts.len()).sum()
  }
}

/// The IP range or relay a contact counts against.
fn range_of(record: &AddressRecord) -> String {
  match record.addrs.first().map(|a| a.ip()) {
    Some(IpAddr::V4(ip)) => {
      let [a, b, c, _] = ip.octets();
      format!("v4:{a}.{b}.{c}")
    }
    Some(IpAddr::V6(ip)) => {
      let s = ip.segments();
      format!("v6:{:x}:{:x}:{:x}", s[0], s[1], s[2])
    }
    None => format!("relay:{}", record.relay.as_deref().unwrap_or_default()),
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
    let mut table = RoutingTable::new(NodeId([0; 32]), 2);
    let far: Vec<AddressRecord> = (1..=255u8)
      .map(|seed| contact(0, seed, [203, 0, 113, seed]))
      .collect::<Result<Vec<_>, _>>()?
      .into_iter()
      .filter(|c| c.node_id().0[0] >= 0x80)
      .collect();
    for record in &far {
      table.insert(record.clone());
    }
    assert_eq!(table.len(), 2, "one /24 holds two places in a bucket");

    let elsewhere = (1..=255u8)
      .map(|seed| contact(1, seed, [198, 51, seed, 1]))
      .collect::<Result<Vec<_>, _>>()?
      .into_iter()
      .find(|c| c.node_id().0[0] >= 0x80)
      .ok_or(NetError::Protocol("no far contact".into()))?;
    table.insert(elsewhere);
    assert_eq!(table.len(), 3);
    Ok(())
  }
}
