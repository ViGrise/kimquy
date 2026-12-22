//! Changing a few entries of a tree without reading the rest of it.
//!
//! The tree is taken as a sequence of pieces, single entries and whole
//! subtrees named by their hash. Subtrees are opened only where a changed
//! key falls or where a new shape cuts through them, and the pieces are put
//! together again as [`super::build`] does. The shape of a tree depends only
//! on its keys, so the root equals that of a tree built from every entry.

use std::collections::BTreeMap;
use std::ops::Bound;

use super::node::{Bounds, Entry, Node, load};
use super::{Key, NodeHash, NodeStore, build, key_level};
use crate::record::MAX_ENTRY;
use crate::{CatalogError, ensure};

/// Changes to a tree: the value each key takes, or `None` to remove the key.
pub type Changes = BTreeMap<Key, Option<Vec<u8>>>;

/// A part of a tree, in key order among its neighbors.
enum Piece {
  Entry(Key, Vec<u8>, u32),
  Subtree(NodeHash, Bounds),
}

/// Applies `changes` to the tree at `root` and returns the root of the
/// resulting tree, whose nodes `store` then holds. Reads and writes the nodes
/// on the paths to the changed keys. Removing a key the tree lacks changes
/// nothing.
pub fn update(
  store: &mut impl NodeStore,
  root: &NodeHash,
  changes: &Changes,
) -> Result<NodeHash, CatalogError> {
  for value in changes.values().flatten() {
    ensure(value.len() <= MAX_ENTRY, || {
      format!("tree value is larger than {MAX_ENTRY} bytes")
    })?;
  }
  let mut pieces = Vec::new();
  splice(store, *root, Bounds::ROOT, changes, &mut pieces)?;
  match assemble(store, pieces)? {
    Some(root) => Ok(root),
    None => build([], store),
  }
}

/// Appends the pieces of the subtree at `hash` to `out`, with the changes
/// whose keys fall within `bounds` applied.
fn splice(
  store: &impl NodeStore,
  hash: NodeHash,
  bounds: Bounds,
  changes: &Changes,
  out: &mut Vec<Piece>,
) -> Result<(), CatalogError> {
  if within(changes, bounds).next().is_none() {
    out.push(Piece::Subtree(hash, bounds));
    return Ok(());
  }
  let (node, _) = load(store, &hash, bounds)?;
  for gap in 0..=node.entries.len() {
    let gap_bounds = bounds.gap(&node, gap);
    match node.child(gap) {
      Some(child) => splice(store, child, gap_bounds, changes, out)?,
      None => out.extend(within(changes, gap_bounds).filter_map(|(key, value)| {
        let value = value.clone()?;
        Some(Piece::Entry(*key, value, key_level(key)))
      })),
    }
    if let Some(entry) = node.entries.get(gap) {
      match changes.get(&entry.key) {
        Some(Some(value)) => out.push(Piece::Entry(entry.key, value.clone(), node.level)),
        Some(None) => {}
        None => out.push(Piece::Entry(entry.key, entry.value.clone(), node.level)),
      }
    }
  }
  Ok(())
}

/// The changes whose keys lie strictly between the bounds.
fn within(changes: &Changes, bounds: Bounds) -> impl Iterator<Item = (&Key, &Option<Vec<u8>>)> {
  let low = bounds.low.map_or(Bound::Unbounded, Bound::Excluded);
  changes
    .range((low, Bound::Unbounded))
    .take_while(move |(key, _)| bounds.high.is_none_or(|high| **key < high))
}

/// Writes the tree of `pieces` and returns its root, or `None` without pieces.
fn assemble(
  store: &mut impl NodeStore,
  mut pieces: Vec<Piece>,
) -> Result<Option<NodeHash>, CatalogError> {
  if pieces.is_empty() {
    return Ok(None);
  }
  if let [Piece::Subtree(hash, _)] = pieces[..] {
    return Ok(Some(hash));
  }
  let level = open_to_top(store, &mut pieces)?;
  let mut left = None;
  let mut entries: Vec<Entry> = Vec::new();
  let mut gap = Vec::new();
  let mut close = |gap: Vec<Piece>, entries: &mut Vec<Entry>, store: &mut _| {
    let child = assemble(store, gap)?;
    match entries.last_mut() {
      Some(entry) => entry.right = child,
      None => left = child,
    }
    Ok::<_, CatalogError>(())
  };
  for piece in pieces {
    match piece {
      Piece::Entry(key, value, at) if at == level => {
        close(std::mem::take(&mut gap), &mut entries, store)?;
        entries.push(Entry {
          key,
          value,
          right: None,
        });
      }
      piece => gap.push(piece),
    }
  }
  close(gap, &mut entries, store)?;
  build::put(
    store,
    &Node {
      level,
      left,
      entries,
    },
  )
  .map(Some)
}

/// Opens subtrees in `pieces` until every entry at the highest level stands
/// by itself, and returns that level.
fn open_to_top(store: &impl NodeStore, pieces: &mut Vec<Piece>) -> Result<u32, CatalogError> {
  loop {
    let top = pieces
      .iter()
      .filter_map(|piece| match piece {
        Piece::Entry(_, _, level) => Some(*level),
        Piece::Subtree(..) => None,
      })
      .max();
    let reaches = |piece: &Piece| match piece {
      Piece::Subtree(_, bounds) => match (bounds.below, top) {
        (Some(below), Some(top)) => below > top,
        _ => true,
      },
      Piece::Entry(..) => false,
    };
    if !pieces.iter().any(reaches) {
      return top.ok_or_else(|| CatalogError::Invalid("a tree part has no entries".into()));
    }
    let mut opened = Vec::with_capacity(pieces.len());
    for piece in std::mem::take(pieces) {
      match piece {
        Piece::Subtree(hash, bounds) if reaches(&Piece::Subtree(hash, bounds)) => {
          let (node, _) = load(store, &hash, bounds)?;
          for gap in 0..=node.entries.len() {
            if let Some(child) = node.child(gap) {
              opened.push(Piece::Subtree(child, bounds.gap(&node, gap)));
            }
            if let Some(entry) = node.entries.get(gap) {
              opened.push(Piece::Entry(entry.key, entry.value.clone(), node.level));
            }
          }
        }
        piece => opened.push(piece),
      }
    }
    *pieces = opened;
  }
}
