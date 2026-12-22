use super::build::put;
use super::node::{Bounds, load};
use super::*;
use crate::CatalogError;
use std::cell::Cell;
use std::collections::BTreeMap;

fn key(n: u32) -> Key {
  *blake3::hash(&n.to_le_bytes()).as_bytes()
}

fn entries(range: std::ops::Range<u32>) -> Vec<(Key, Vec<u8>)> {
  range.map(|n| (key(n), n.to_le_bytes().to_vec())).collect()
}

#[test]
fn the_root_depends_only_on_the_entries() -> Result<(), CatalogError> {
  let mut store = MemoryNodes::new();
  let forward = build(entries(0..2000), &mut store)?;
  let mut reversed = entries(0..2000);
  reversed.reverse();
  assert_eq!(build(reversed, &mut store)?, forward);
  assert_ne!(build(entries(0..1999), &mut store)?, forward);

  let mut seen = Vec::new();
  for_each(&store, &forward, |k, _| {
    seen.push(*k);
    Ok(())
  })?;
  let mut expected: Vec<Key> = (0..2000).map(key).collect();
  expected.sort();
  assert_eq!(seen, expected);
  Ok(())
}

#[test]
fn proofs_show_presence_and_absence() -> Result<(), CatalogError> {
  let mut store = MemoryNodes::new();
  let root = build(entries(0..500), &mut store)?;
  let (value, proof) = get_with_proof(&store, &root, &key(42))?;
  assert_eq!(value, Some(42u32.to_le_bytes().to_vec()));
  assert_eq!(verify_proof(&root, &key(42), &proof)?, value);

  let (absent, proof) = get_with_proof(&store, &root, &key(9999))?;
  assert_eq!(absent, None);
  assert_eq!(verify_proof(&root, &key(9999), &proof)?, None);

  // A proof for one key says nothing about a key off its path.
  let (_, proof) = get_with_proof(&store, &root, &key(1))?;
  let other = (0..500)
    .map(key)
    .find(|k| verify_proof(&root, k, &proof).is_err());
  assert!(other.is_some());
  Ok(())
}

#[test]
fn fetching_a_new_version_copies_only_changed_nodes() -> Result<(), CatalogError> {
  let mut remote = MemoryNodes::new();
  let old = build(entries(0..3000), &mut remote)?;
  let mut changed = entries(0..3000);
  changed[1500].1 = b"changed".to_vec();
  let new = build(changed, &mut remote)?;

  let mut local = MemoryNodes::new();
  let first = fetch(&old, &mut local, &remote)?;
  let second = fetch(&new, &mut local, &remote)?;
  assert_eq!(first, local.len() - second);
  assert!(
    second > 0 && second <= 4,
    "copied {second} nodes for one changed entry"
  );
  assert_eq!(get(&local, &new, &key(1500))?, Some(b"changed".to_vec()));
  Ok(())
}

#[test]
fn a_tree_synced_into_a_folder_reads_back_after_reopening() -> Result<(), Box<dyn std::error::Error>>
{
  let mut remote = MemoryNodes::new();
  let root = build(entries(0..300), &mut remote)?;
  let dir = tempfile::tempdir()?;
  let copied = fetch(&root, &mut FolderNodes::open(dir.path())?, &remote)?;
  assert_eq!(copied, remote.len());

  let mut reopened = FolderNodes::open(dir.path())?;
  assert_eq!(fetch(&root, &mut reopened, &remote)?, 0);
  assert_eq!(
    get(&reopened, &root, &key(7))?,
    Some(7u32.to_le_bytes().to_vec())
  );
  Ok(())
}

#[test]
fn a_tampered_or_reshaped_tree_is_refused() -> Result<(), CatalogError> {
  let mut store = MemoryNodes::new();
  let root = build(entries(0..300), &mut store)?;
  let (node, _) = load(&store, &root, Bounds::ROOT)?;

  // The same keys under a root at a different level: well-formed CBOR, wrong shape.
  let mut flattened = node.clone();
  flattened.level += 1;
  let fake_root = put(&mut store, &flattened)?;
  assert!(get(&store, &fake_root, &key(0)).is_err());

  // A node whose bytes do not match the hash it is stored under.
  let mut tampered = MemoryNodes::new();
  let bytes = store.node(&root)?.ok_or(CatalogError::MissingNode(root))?;
  tampered.put_node(root, [bytes.as_slice(), b"x"].concat())?;
  assert!(matches!(
    fetch(&root, &mut MemoryNodes::new(), &tampered),
    Err(CatalogError::Invalid(_))
  ));
  Ok(())
}

/// Counts the nodes read from a store.
struct Counting {
  nodes: MemoryNodes,
  reads: Cell<usize>,
}

impl NodeSource for Counting {
  fn node(&self, hash: &NodeHash) -> Result<Option<Vec<u8>>, CatalogError> {
    self.reads.set(self.reads.get() + 1);
    self.nodes.node(hash)
  }
}

impl NodeStore for Counting {
  fn put_node(&mut self, hash: NodeHash, bytes: Vec<u8>) -> Result<(), CatalogError> {
    self.nodes.put_node(hash, bytes)
  }

  fn has_node(&self, hash: &NodeHash) -> Result<bool, CatalogError> {
    self.nodes.has_node(hash)
  }
}

#[test]
fn updating_a_tree_gives_the_tree_built_from_its_entries() -> Result<(), CatalogError> {
  let mut store = MemoryNodes::new();
  let mut all: BTreeMap<Key, Vec<u8>> = BTreeMap::new();
  let mut root = build([], &mut store)?;
  let mut draws = blake3::Hasher::new().update(b"updates").finalize_xof();
  let mut draw = |below: u32| {
    let mut bytes = [0; 4];
    draws.fill(&mut bytes);
    u32::from_le_bytes(bytes) % below
  };
  for round in 0..400u32 {
    // The tree grows, then shrinks to nothing and grows again.
    let removing = if round % 200 < 120 { 2 } else { 9 };
    let mut changes = Changes::new();
    for _ in 0..=draw(40) {
      let key = key(draw(600));
      let value = (draw(10) >= removing).then(|| round.to_le_bytes().to_vec());
      changes.insert(key, value);
    }
    if round % 200 == 199 {
      changes.extend(all.keys().map(|key| (*key, None)));
      changes.values_mut().for_each(|value| *value = None);
    }
    root = update(&mut store, &root, &changes)?;
    for (key, value) in changes {
      match value {
        Some(value) => all.insert(key, value),
        None => all.remove(&key),
      };
    }
    // Built elsewhere, so the updated tree has to hold its own nodes.
    assert_eq!(root, build(all.clone(), &mut MemoryNodes::new())?);
    let mut seen = BTreeMap::new();
    for_each(&store, &root, |key, value| {
      seen.insert(*key, value.to_vec());
      Ok(())
    })?;
    assert_eq!(seen, all, "round {round}");
  }
  Ok(())
}

#[test]
fn updating_one_entry_reads_a_few_nodes_of_a_large_tree() -> Result<(), CatalogError> {
  let mut store = Counting {
    nodes: MemoryNodes::new(),
    reads: Cell::new(0),
  };
  let root = build(entries(0..50_000), &mut store)?;
  for n in 50_000..50_100 {
    store.reads.set(0);
    let changes = Changes::from([(key(n), Some(b"new".to_vec()))]);
    update(&mut store, &root, &changes)?;
    let reads = store.reads.get();
    assert!(reads <= 20, "read {reads} nodes to add one entry");
  }
  Ok(())
}
