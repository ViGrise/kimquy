//! Copying the nodes of a remote tree into a local store.

use super::node::{Bounds, load};
use super::{NodeHash, NodeSource, NodeStore};
use crate::CatalogError;

/// Copies into `local` every node of the tree at `root` that it lacks, reading
/// them from `remote`, and returns how many were copied. Subtrees `local`
/// already has are skipped, so syncing a new version fetches only the nodes
/// that changed. A node is kept only after its whole subtree, so a node in
/// `local` always means its subtree is there too.
pub fn fetch(
  root: &NodeHash,
  local: &mut impl NodeStore,
  remote: &impl NodeSource,
) -> Result<usize, CatalogError> {
  fetch_node(root, Bounds::ROOT, local, remote)
}

fn fetch_node(
  hash: &NodeHash,
  bounds: Bounds,
  local: &mut impl NodeStore,
  remote: &impl NodeSource,
) -> Result<usize, CatalogError> {
  if local.has_node(hash)? {
    return Ok(0);
  }
  let (node, bytes) = load(remote, hash, bounds)?;
  let mut copied = 1;
  for gap in 0..=node.entries.len() {
    if let Some(child) = node.child(gap) {
      copied += fetch_node(&child, bounds.gap(&node, gap), local, remote)?;
    }
  }
  local.put_node(*hash, bytes)?;
  Ok(copied)
}
