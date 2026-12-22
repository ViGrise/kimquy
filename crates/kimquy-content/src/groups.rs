//! Cutting the stored stream into groups.

use std::ops::Range;

use crate::BLOCK_SIZE;

/// Bytes in a full group: one block per data shard.
pub fn group_size(data_shards: usize) -> u64 {
  data_shards as u64 * BLOCK_SIZE as u64
}

/// Byte ranges of the groups of a stored stream of `stored_len` bytes. Every
/// group but the last is full; an empty stream has no groups.
pub fn group_ranges(stored_len: u64, data_shards: usize) -> impl Iterator<Item = Range<u64>> {
  (0..group_count(stored_len, data_shards))
    .filter_map(move |group| group_range(stored_len, data_shards, group))
}

/// Number of groups of a stored stream of `stored_len` bytes.
pub fn group_count(stored_len: u64, data_shards: usize) -> u64 {
  stored_len.div_ceil(group_size(data_shards).max(1))
}

/// Byte range of group `group`, if the stream has it.
pub fn group_range(stored_len: u64, data_shards: usize, group: u64) -> Option<Range<u64>> {
  let size = group_size(data_shards).max(1);
  let start = group
    .checked_mul(size)
    .filter(|start| *start < stored_len)?;
  Some(start..start.saturating_add(size).min(stored_len))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn groups_cover_the_stream_without_padding() {
    let full = group_size(10);
    let ranges: Vec<_> = group_ranges(2 * full + 5, 10).collect();
    assert_eq!(
      ranges,
      vec![0..full, full..2 * full, 2 * full..2 * full + 5]
    );
    assert_eq!(group_ranges(0, 10).count(), 0);
    assert_eq!(group_range(2 * full + 5, 10, 3), None);
    assert_eq!(group_range(2 * full, 10, 2), None);
  }
}
