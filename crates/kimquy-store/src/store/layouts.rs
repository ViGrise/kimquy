//! Layout records kept in memory.
//!
//! A record holds a hash for every shard of its file, 1.3 KB for each 10 MiB
//! at the default coding, so those of a large catalog do not fit in memory.
//! The ones used last stay, within a bound; the others are read again.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;
use std::sync::Arc;

use kimquy_content::HASH_LEN;
use kimquy_erasure::LayoutRecord;

/// Bytes of shard hashes kept, those of about a terabyte of files.
const KEPT: usize = 128 << 20;

/// The layout records used last, by `K`.
#[derive(Debug)]
pub struct LayoutCache<K> {
  /// Each record with the turn it was last used in.
  records: HashMap<K, (Arc<LayoutRecord>, u64)>,
  by_turn: BTreeMap<u64, K>,
  bytes: usize,
  turn: u64,
}

impl<K> Default for LayoutCache<K> {
  fn default() -> Self {
    Self {
      records: HashMap::new(),
      by_turn: BTreeMap::new(),
      bytes: 0,
      turn: 0,
    }
  }
}

impl<K: Copy + Eq + Hash> LayoutCache<K> {
  /// The record under `key`, if it is kept.
  pub fn get(&mut self, key: &K) -> Option<Arc<LayoutRecord>> {
    let (layout, turn) = self.records.get_mut(key)?;
    self.turn += 1;
    self.by_turn.remove(turn);
    *turn = self.turn;
    self.by_turn.insert(self.turn, *key);
    Some(Arc::clone(layout))
  }

  /// Keeps `layout` under `key`, in place of the records used longest ago
  /// when they take too much together. The record kept last always stays.
  pub fn insert(&mut self, key: K, layout: Arc<LayoutRecord>) {
    self.remove(&key);
    self.turn += 1;
    self.bytes += size(&layout);
    self.records.insert(key, (layout, self.turn));
    self.by_turn.insert(self.turn, key);
    while self.bytes > KEPT && self.records.len() > 1 {
      let Some((_, oldest)) = self.by_turn.pop_first() else {
        break;
      };
      if let Some((layout, _)) = self.records.remove(&oldest) {
        self.bytes -= size(&layout);
      }
    }
  }

  /// Drops the record under `key`.
  pub fn remove(&mut self, key: &K) {
    if let Some((layout, turn)) = self.records.remove(key) {
      self.by_turn.remove(&turn);
      self.bytes -= size(&layout);
    }
  }

  /// Drops every record.
  pub fn clear(&mut self) {
    *self = Self::default();
  }
}

/// Bytes a record takes in memory, near enough to bound many of them.
fn size(layout: &LayoutRecord) -> usize {
  layout.group_count() * layout.params().total() * HASH_LEN + size_of::<LayoutRecord>()
}

#[cfg(test)]
mod tests {
  use super::*;
  use kimquy_content::{BlockSize, Codec, ContentId};
  use kimquy_erasure::{CodingParams, ErasureError};

  /// The layout of a file whose shard hashes take 32 MiB.
  fn large(n: u8) -> Result<Arc<LayoutRecord>, ErasureError> {
    let params = CodingParams::new(4, 4)?;
    let groups = (32 << 20) / (params.total() * HASH_LEN);
    let len = groups as u64 * BlockSize::MIN.group_size(params.data());
    let hashes = vec![[n; HASH_LEN]; groups * params.total()];
    LayoutRecord::new(
      ContentId([n; 32]),
      len,
      Codec::None,
      len,
      params,
      BlockSize::MIN,
      hashes,
    )
    .map(Arc::new)
  }

  #[test]
  fn the_records_used_last_stay_within_the_bound() -> Result<(), ErasureError> {
    let mut cache = LayoutCache::default();
    for n in 0..3 {
      cache.insert(n, large(n)?);
    }
    assert!(cache.get(&0).is_some());
    for n in 3..5 {
      cache.insert(n, large(n)?);
    }
    let kept: Vec<u8> = (0..5).filter(|n| cache.records.contains_key(n)).collect();
    assert_eq!(kept, [0, 3, 4], "1 and 2 were used longest ago");
    assert!(cache.bytes <= KEPT);
    cache.insert(4, large(4)?);
    cache.remove(&0);
    assert_eq!(cache.records.len(), cache.by_turn.len());
    assert_eq!(cache.bytes, 2 * size(&*large(3)?));
    Ok(())
  }
}
