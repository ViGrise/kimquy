//! Tree nodes: hashing, levels, encoding and checked loading.

use std::fmt;

use ciborium::Value;
use kimquy_content::cbor::{
  Fields, MapBuilder, as_bytes, as_hash, canonical_bytes, decode_canonical,
};
use kimquy_content::{HASH_LEN, write_hex};

use super::{Key, NodeSource};
use crate::record::MAX_ENTRY;
use crate::{CatalogError, ensure};

/// Largest encoded node, in bytes.
const MAX_NODE: usize = 16 * 1024 * 1024;
const LEVEL_CONTEXT: &str = "kimquy-catalog-tree-level-v1";

/// Hash of an encoded tree node; the root hash names a whole tree.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeHash(pub [u8; HASH_LEN]);

impl NodeHash {
  pub(super) fn of(bytes: &[u8]) -> Self {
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
pub(super) struct Node {
  pub(super) level: u32,
  pub(super) left: Option<NodeHash>,
  pub(super) entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Entry {
  pub(super) key: Key,
  pub(super) value: Vec<u8>,
  pub(super) right: Option<NodeHash>,
}

impl Node {
  pub(super) fn encode(&self) -> Result<Vec<u8>, CatalogError> {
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

  pub(super) fn decode(bytes: &[u8]) -> Result<Self, CatalogError> {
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

  pub(super) fn child(&self, gap: usize) -> Option<NodeHash> {
    if gap == 0 {
      self.left
    } else {
      self.entries[gap - 1].right
    }
  }
}

/// Where a node sits: the open key range it must stay in and the level it must stay below.
#[derive(Clone, Copy)]
pub(super) struct Bounds {
  pub(super) low: Option<Key>,
  pub(super) high: Option<Key>,
  pub(super) below: Option<u32>,
}

impl Bounds {
  pub(super) const ROOT: Self = Self {
    low: None,
    high: None,
    below: None,
  };

  pub(super) fn gap(&self, node: &Node, gap: usize) -> Self {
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
pub(super) fn load(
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
