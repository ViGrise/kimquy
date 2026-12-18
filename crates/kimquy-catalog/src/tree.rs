//! Merkle search trees keyed by ContentID.
//!
//! Each key has a level: the number of leading zero 4-bit digits of its
//! level hash, so about one key in 16 rises a level. A node holds the keys of
//! one level in order, and between them points to the subtree of the keys
//! that fall in that gap, whose root is at the highest level among them.
//! The shape therefore depends only on the keys, so two nodes with the same
//! entries have the same root hash whatever order they were added in.
//!
//! Nodes are deterministic CBOR addressed by their BLAKE3 hash. Every read
//! checks the hash, key order, key levels and key ranges, so a node source
//! cannot pass off a malformed tree or a false proof.

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use ciborium::Value;
use kimquy_content::cbor::{
  Fields, MapBuilder, as_bytes, as_hash, canonical_bytes, decode_canonical,
};
use kimquy_content::{HASH_LEN, write_hex};

use crate::record::MAX_ENTRY;
use crate::{CatalogError, ensure};

/// Largest encoded node, in bytes.
const MAX_NODE: usize = 16 * 1024 * 1024;
const LEVEL_CONTEXT: &str = "kimquy-catalog-tree-level-v1";

/// A tree key: a ContentID.
pub type Key = [u8; HASH_LEN];

/// The encoded nodes on the path from a root to a key.
pub type Proof = Vec<Vec<u8>>;

/// Hash of an encoded tree node; the root hash names a whole tree.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeHash(pub [u8; HASH_LEN]);

impl NodeHash {
  fn of(bytes: &[u8]) -> Self {
    Self(*blake3::hash(bytes).as_bytes())
  }
}

impl fmt::Display for NodeHash {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write_hex(f, &self.0)
  }
}

impl fmt::Debug for NodeHash {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "NodeHash(")?;
    write_hex(f, &self.0)?;
    write!(f, ")")
  }
}

/// Where tree nodes are read from: a local store or a peer.
pub trait NodeSource {
  /// The encoded node with `hash`, if this source has it.
  fn node(&self, hash: &NodeHash) -> Result<Option<Vec<u8>>, CatalogError>;
}

/// A node source that also keeps nodes.
pub trait NodeStore: NodeSource {
  /// Keeps an encoded node under its hash.
  fn put_node(&mut self, hash: NodeHash, bytes: Vec<u8>) -> Result<(), CatalogError>;

  /// Whether the store has the node with `hash`.
  fn has_node(&self, hash: &NodeHash) -> Result<bool, CatalogError> {
    Ok(self.node(hash)?.is_some())
  }
}

/// Tree nodes kept in memory.
#[derive(Debug, Default, Clone)]
pub struct MemoryNodes(HashMap<NodeHash, Vec<u8>>);

impl MemoryNodes {
  /// An empty store.
  pub fn new() -> Self {
    Self::default()
  }

  /// Number of nodes held.
  pub fn len(&self) -> usize {
    self.0.len()
  }

  /// Whether no node is held.
  pub fn is_empty(&self) -> bool {
    self.0.is_empty()
  }
}

impl NodeSource for MemoryNodes {
  fn node(&self, hash: &NodeHash) -> Result<Option<Vec<u8>>, CatalogError> {
    Ok(self.0.get(hash).cloned())
  }
}

impl NodeStore for MemoryNodes {
  fn put_node(&mut self, hash: NodeHash, bytes: Vec<u8>) -> Result<(), CatalogError> {
    self.0.insert(hash, bytes);
    Ok(())
  }

  fn has_node(&self, hash: &NodeHash) -> Result<bool, CatalogError> {
    Ok(self.0.contains_key(hash))
  }
}

/// Tree nodes kept as plain files named by their hash, under
/// `<folder>/<first two hex digits>/<hash>`. Nodes are content-addressed, so
/// catalogs that share a node keep one file. A file is written under a
/// temporary name and renamed, so a crash never leaves a partial node.
#[derive(Debug, Clone)]
pub struct FolderNodes {
  folder: PathBuf,
}

impl FolderNodes {
  /// Keeps nodes under `folder`, creating it when missing.
  pub fn open(folder: &Path) -> Result<Self, CatalogError> {
    fs::create_dir_all(folder).map_err(|e| io_error(folder, e))?;
    Ok(Self {
      folder: folder.to_path_buf(),
    })
  }

  fn path(&self, hash: &NodeHash) -> PathBuf {
    let name = hash.to_string();
    self.folder.join(&name[..2]).join(name)
  }
}

impl NodeSource for FolderNodes {
  fn node(&self, hash: &NodeHash) -> Result<Option<Vec<u8>>, CatalogError> {
    let path = self.path(hash);
    match fs::read(&path) {
      Ok(bytes) => Ok(Some(bytes)),
      Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
      Err(e) => Err(io_error(&path, e)),
    }
  }
}

impl NodeStore for FolderNodes {
  fn put_node(&mut self, hash: NodeHash, bytes: Vec<u8>) -> Result<(), CatalogError> {
    let path = self.path(&hash);
    if path.exists() {
      return Ok(());
    }
    let dir = path.parent().unwrap_or(&self.folder);
    fs::create_dir_all(dir).map_err(|e| io_error(dir, e))?;
    let temp = path.with_extension("kimquy-tmp");
    let write = || -> io::Result<()> {
      let mut file = fs::File::create(&temp)?;
      file.write_all(&bytes)?;
      file.sync_all()?;
      fs::rename(&temp, &path)
    };
    write().map_err(|e| io_error(&path, e))
  }

  fn has_node(&self, hash: &NodeHash) -> Result<bool, CatalogError> {
    Ok(self.path(hash).exists())
  }
}

fn io_error(path: &Path, e: io::Error) -> CatalogError {
  CatalogError::Io(format!("{}: {e}", path.display()))
}

/// The level of `key` in every tree.
pub fn key_level(key: &Key) -> u32 {
  let mut hasher = blake3::Hasher::new_derive_key(LEVEL_CONTEXT);
  hasher.update(key);
  let hash = hasher.finalize();
  let mut level = 0;
  for byte in hash.as_bytes() {
    if *byte == 0 {
      level += 2;
      continue;
    }
    if *byte < 0x10 {
      level += 1;
    }
    break;
  }
  level
}

#[derive(Debug, Clone, PartialEq)]
struct Node {
  level: u32,
  left: Option<NodeHash>,
  entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq)]
struct Entry {
  key: Key,
  value: Vec<u8>,
  right: Option<NodeHash>,
}

impl Node {
  fn encode(&self) -> Result<Vec<u8>, CatalogError> {
    let entries = self
      .entries
      .iter()
      .map(|e| {
        MapBuilder::new()
          .bytes("key", &e.key)
          .bytes("value", &e.value)
          .opt("right", e.right.map(|h| Value::Bytes(h.0.to_vec())))
          .build()
      })
      .collect();
    let map = MapBuilder::new()
      .uint("level", u64::from(self.level))
      .opt("left", self.left.map(|h| Value::Bytes(h.0.to_vec())))
      .value("entries", Value::Array(entries));
    let bytes = canonical_bytes(map.build())?;
    ensure(bytes.len() <= MAX_NODE, || {
      format!("tree node is larger than {MAX_NODE} bytes")
    })?;
    Ok(bytes)
  }

  fn decode(bytes: &[u8]) -> Result<Self, CatalogError> {
    ensure(bytes.len() <= MAX_NODE, || {
      format!("tree node is larger than {MAX_NODE} bytes")
    })?;
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    let level = u32::try_from(fields.uint("level")?)
      .map_err(|_| CatalogError::Invalid("tree level is too large".into()))?;
    let left = fields.hash_opt("left")?.map(NodeHash);
    let entries = fields
      .array("entries")?
      .into_iter()
      .map(|value| {
        let mut entry = Fields::new(value)?;
        let key = as_hash(entry.take("key")?, "tree key")?;
        let value = as_bytes(entry.take("value")?, "tree value")?;
        let right = entry.hash_opt("right")?.map(NodeHash);
        let rest = entry.finish()?;
        ensure(rest.is_empty(), || {
          "tree entries take no extension keys".into()
        })?;
        ensure(value.len() <= MAX_ENTRY, || {
          format!("tree value is larger than {MAX_ENTRY} bytes")
        })?;
        Ok(Entry { key, value, right })
      })
      .collect::<Result<Vec<_>, CatalogError>>()?;
    let rest = fields.finish()?;
    ensure(rest.is_empty(), || {
      "tree nodes take no extension keys".into()
    })?;
    Ok(Self {
      level,
      left,
      entries,
    })
  }

  fn child(&self, gap: usize) -> Option<NodeHash> {
    if gap == 0 {
      self.left
    } else {
      self.entries[gap - 1].right
    }
  }
}

/// Where a node sits: the open key range it must stay in and the level it must stay below.
#[derive(Clone, Copy)]
struct Bounds {
  low: Option<Key>,
  high: Option<Key>,
  below: Option<u32>,
}

impl Bounds {
  const ROOT: Self = Self {
    low: None,
    high: None,
    below: None,
  };

  fn gap(&self, node: &Node, gap: usize) -> Self {
    Self {
      low: if gap == 0 {
        self.low
      } else {
        Some(node.entries[gap - 1].key)
      },
      high: node.entries.get(gap).map(|e| e.key).or(self.high),
      below: Some(node.level),
    }
  }
}

/// Reads a node from `source` and checks it against its hash and its place in the tree.
fn load(
  source: &impl NodeSource,
  hash: &NodeHash,
  bounds: Bounds,
) -> Result<(Node, Vec<u8>), CatalogError> {
  let bytes = source.node(hash)?.ok_or(CatalogError::MissingNode(*hash))?;
  ensure(NodeHash::of(&bytes) == *hash, || {
    format!("tree node {hash} does not match its hash")
  })?;
  let node = Node::decode(&bytes)?;
  let malformed = |what: &str| CatalogError::Invalid(format!("tree node {hash}: {what}"));
  if let Some(parent) = bounds.below {
    if node.level >= parent {
      return Err(malformed("level is not below its parent's"));
    }
    if node.entries.is_empty() {
      return Err(malformed("an inner node has no entries"));
    }
  } else if node.entries.is_empty() && (node.level != 0 || node.left.is_some()) {
    return Err(malformed("an empty tree has one empty node"));
  }
  if node.entries.windows(2).any(|w| w[0].key >= w[1].key) {
    return Err(malformed("keys are not in order"));
  }
  for entry in &node.entries {
    if key_level(&entry.key) != node.level {
      return Err(malformed("a key is at the wrong level"));
    }
    if bounds.low.is_some_and(|low| entry.key <= low)
      || bounds.high.is_some_and(|high| entry.key >= high)
    {
      return Err(malformed("a key is outside its gap"));
    }
  }
  Ok((node, bytes))
}

/// The child hashes of an encoded node, after checking the node against
/// `hash`. A fetcher uses it to walk a peer's tree and gather the nodes it
/// lacks; [`fetch`] then checks the whole tree before keeping any of them.
pub fn children(hash: &NodeHash, bytes: &[u8]) -> Result<Vec<NodeHash>, CatalogError> {
  ensure(NodeHash::of(bytes) == *hash, || {
    format!("tree node {hash} does not match its hash")
  })?;
  let node = Node::decode(bytes)?;
  Ok(
    (0..=node.entries.len())
      .filter_map(|gap| node.child(gap))
      .collect(),
  )
}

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

fn put(store: &mut impl NodeStore, node: &Node) -> Result<NodeHash, CatalogError> {
  let bytes = node.encode()?;
  let hash = NodeHash::of(&bytes);
  store.put_node(hash, bytes)?;
  Ok(hash)
}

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

#[cfg(test)]
mod tests {
  use super::*;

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
  fn a_tree_synced_into_a_folder_reads_back_after_reopening()
  -> Result<(), Box<dyn std::error::Error>> {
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
}
