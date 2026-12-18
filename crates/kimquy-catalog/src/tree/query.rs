//! Lookups, proofs and ordered walks over a tree.

use super::node::{Bounds, load};
use super::{Key, MemoryNodes, NodeHash, NodeSource, NodeStore, Proof};
use crate::CatalogError;

/// Looks up `key` in the tree at `root`. Also returns the encoded nodes on
/// the path, which prove the answer to anyone who trusts `root`.
pub fn get_with_proof(
  source: &impl NodeSource,
  root: &NodeHash,
  key: &Key,
) -> Result<(Option<Vec<u8>>, Proof), CatalogError> {
  let mut proof = Vec::new();
  let mut hash = *root;
  let mut bounds = Bounds::ROOT;
  loop {
    let (node, bytes) = load(source, &hash, bounds)?;
    proof.push(bytes);
    match node.entries.binary_search_by(|e| e.key.cmp(key)) {
      Ok(found) => return Ok((Some(node.entries[found].value.clone()), proof)),
      Err(gap) => match node.child(gap) {
        None => return Ok((None, proof)),
        Some(child) => {
          bounds = bounds.gap(&node, gap);
          hash = child;
        }
      },
    }
  }
}

/// Looks up `key` in the tree at `root`.
pub fn get(
  source: &impl NodeSource,
  root: &NodeHash,
  key: &Key,
) -> Result<Option<Vec<u8>>, CatalogError> {
  Ok(get_with_proof(source, root, key)?.0)
}

/// Checks a proof from [`get_with_proof`] against `root` and returns the
/// value it proves for `key`, or `None` when it proves the key is absent.
pub fn verify_proof(
  root: &NodeHash,
  key: &Key,
  proof: &[Vec<u8>],
) -> Result<Option<Vec<u8>>, CatalogError> {
  let mut nodes = MemoryNodes::new();
  for bytes in proof {
    nodes.put_node(NodeHash::of(bytes), bytes.clone())?;
  }
  get(&nodes, root, key)
}

/// Calls `visit` with every entry of the tree at `root`, in key order.
pub fn for_each(
  source: &impl NodeSource,
  root: &NodeHash,
  mut visit: impl FnMut(&Key, &[u8]) -> Result<(), CatalogError>,
) -> Result<(), CatalogError> {
  walk(source, root, Bounds::ROOT, &mut visit)
}

fn walk(
  source: &impl NodeSource,
  hash: &NodeHash,
  bounds: Bounds,
  visit: &mut impl FnMut(&Key, &[u8]) -> Result<(), CatalogError>,
) -> Result<(), CatalogError> {
  let (node, _) = load(source, hash, bounds)?;
  for gap in 0..=node.entries.len() {
    if let Some(child) = node.child(gap) {
      walk(source, &child, bounds.gap(&node, gap), visit)?;
    }
    if let Some(entry) = node.entries.get(gap) {
      visit(&entry.key, &entry.value)?;
    }
  }
  Ok(())
}
