//! Iterative lookups and storing values on the closest nodes.

use std::collections::{BTreeMap, HashSet};

use tokio::task::JoinSet;

use super::store::Origin;
use super::{AddressRecord, Dht, K, NodeId, PATHS, Query, UNREACHABLE_FOR, ValueKind, lock};

impl Dht {
  pub(super) async fn store_everywhere(
    &self,
    kind: ValueKind,
    key: [u8; 32],
    value: Vec<u8>,
  ) -> usize {
    let (closest, _) = self.lookup(NodeId(key), None).await;
    let own = *self.inner.secret.public().as_bytes();
    let kept = self.store_local(own, kind, key, value.clone(), Origin::Trusted);
    let mut stored = usize::from(kept.await);
    let mut calls = JoinSet::new();
    for record in closest {
      let dht = self.clone();
      let query = Query::Store(kind, key, value.clone());
      calls.spawn(async move {
        let addr = record.endpoint_addr().ok()?;
        dht.rpc(&addr, query).await.ok().map(|r| r.stored)
      });
    }
    while let Some(result) = calls.join_next().await {
      stored += usize::from(matches!(result, Ok(Some(true))));
    }
    stored
  }

  /// Iterative lookup over [`PATHS`] disjoint paths, as in S/Kademlia. Each
  /// path keeps its own shortlist and no node is queried by two paths, so
  /// nodes that answer with each other's contacts can capture only the paths
  /// that reach them. Returns the [`K`] closest nodes that answered on any
  /// path and, when `value` is set, the values each of them returned for it.
  pub(super) async fn lookup(
    &self,
    target: NodeId,
    value: Option<(ValueKind, [u8; 32])>,
  ) -> (Vec<AddressRecord>, Vec<Vec<Vec<u8>>>) {
    type Shortlist = BTreeMap<[u8; 32], AddressRecord>;
    let mut paths: Vec<Shortlist> = vec![Shortlist::new(); PATHS];
    let start = lock(&self.inner.table).closest(&target, K);
    for (n, record) in start.into_iter().enumerate() {
      paths[n % PATHS].insert(record.node_id().distance(&target), record);
    }
    let mut used = HashSet::new();
    let mut answered: Shortlist = BTreeMap::new();
    let mut values = Vec::new();
    if let Some((kind, key)) = value {
      values.push(lock(&self.inner.store).values(kind, &key));
    }
    let query = match value {
      Some((kind, key)) => Query::FindValue(kind, key),
      None => Query::FindNode(target),
    };
    // Each path sends its next query as soon as its last one ends, so a node
    // that does not answer holds up only its own path.
    let mut calls = JoinSet::new();
    let mut busy = [false; PATHS];
    loop {
      for (path, shortlist) in paths.iter().enumerate() {
        if busy[path] {
          continue;
        }
        let next = shortlist
          .values()
          .take(K)
          .find(|r| !used.contains(&r.node_id()) && !self.recently_unreachable(&r.node_id()))
          .cloned();
        let Some(record) = next else { continue };
        used.insert(record.node_id());
        busy[path] = true;
        let dht = self.clone();
        let query = query.clone();
        calls.spawn(async move {
          let result = match record.endpoint_addr() {
            Ok(addr) => dht.rpc(&addr, query).await,
            Err(e) => Err(e),
          };
          (path, record, result)
        });
      }
      let Some(Ok((path, record, result))) = calls.join_next().await else {
        break;
      };
      busy[path] = false;
      let distance = record.node_id().distance(&target);
      match result {
        Ok(response) => {
          values.push(response.values);
          for node in response.nodes {
            if node.node_id() != self.inner.own {
              paths[path]
                .entry(node.node_id().distance(&target))
                .or_insert(node);
            }
          }
          answered.insert(distance, record);
        }
        Err(_) => {
          paths[path].remove(&distance);
          lock(&self.inner.table).remove(&record.node_id());
        }
      }
    }
    (answered.into_values().take(K).collect(), values)
  }

  fn recently_unreachable(&self, node: &NodeId) -> bool {
    lock(&self.inner.unreachable)
      .get(node)
      .is_some_and(|at| at.elapsed() < UNREACHABLE_FOR)
  }
}
