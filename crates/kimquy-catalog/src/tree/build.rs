//! Building a tree from its entries.

use super::node::{Entry, Node};
use super::{Key, NodeHash, NodeStore, key_level};
use crate::record::MAX_ENTRY;
use crate::{CatalogError, ensure};

/// Builds the tree of `entries` in `store` and returns its root. Fails when a key appears twice.
pub fn build(
  entries: impl IntoIterator<Item = (Key, Vec<u8>)>,
  store: &mut impl NodeStore,
) -> Result<NodeHash, CatalogError> {
  let mut items: Vec<(Key, Vec<u8>, u32)> = entries
    .into_iter()
    .map(|(key, value)| (key, value, key_level(&key)))
    .collect();
  items.sort_by_key(|item| item.0);
  ensure(items.windows(2).all(|w| w[0].0 != w[1].0), || {
    "a key appears twice in one tree".into()
  })?;
  for (_, value, _) in &items {
    ensure(value.len() <= MAX_ENTRY, || {
      format!("tree value is larger than {MAX_ENTRY} bytes")
    })?;
  }
  if items.is_empty() {
    return put(
      store,
      &Node {
        level: 0,
        left: None,
        entries: Vec::new(),
      },
    );
  }
  build_range(&items, store)
}

fn build_range(
  items: &[(Key, Vec<u8>, u32)],
  store: &mut impl NodeStore,
) -> Result<NodeHash, CatalogError> {
  let level = items.iter().map(|i| i.2).max().unwrap_or(0);
  let subtree = |range: &[(Key, Vec<u8>, u32)], store: &mut _| {
    if range.is_empty() {
      Ok(None)
    } else {
      build_range(range, store).map(Some)
    }
  };
  let pivots: Vec<usize> = items
    .iter()
    .enumerate()
    .filter(|(_, i)| i.2 == level)
    .map(|(p, _)| p)
    .collect();
  let mut node = Node {
    level,
    left: subtree(&items[..pivots[0]], store)?,
    entries: Vec::new(),
  };
  for (n, &pivot) in pivots.iter().enumerate() {
    let end = pivots.get(n + 1).copied().unwrap_or(items.len());
    node.entries.push(Entry {
      key: items[pivot].0,
      value: items[pivot].1.clone(),
      right: subtree(&items[pivot + 1..end], store)?,
    });
  }
  put(store, &node)
}

pub(super) fn put(store: &mut impl NodeStore, node: &Node) -> Result<NodeHash, CatalogError> {
  let bytes = node.encode()?;
  let hash = NodeHash::of(&bytes);
  store.put_node(hash, bytes)?;
  Ok(hash)
}
