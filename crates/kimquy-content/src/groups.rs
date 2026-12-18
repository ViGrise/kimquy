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
  let size = group_size(data_shards).max(1);
  (0..stored_len.div_ceil(size)).map(move |g| g * size..((g + 1) * size).min(stored_len))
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
  }
}
