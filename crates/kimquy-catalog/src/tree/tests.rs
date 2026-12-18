use super::build::put;
use super::node::{Bounds, load};
use super::*;
use crate::CatalogError;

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
