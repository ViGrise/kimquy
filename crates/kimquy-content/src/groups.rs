//! Cutting the stored stream into groups.

use std::fmt;
use std::ops::Range;

/// Bytes a full shard holds, which every group of a file shares: a power of
/// two from 1 MiB to 16 MiB. Larger blocks mean fewer shards to keep track
/// of, and more memory to encode a group and more bytes to read a part of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockSize(u32);

impl BlockSize {
  /// The smallest block, 1 MiB.
  pub const MIN: Self = Self(1 << 20);
  /// The largest block, 16 MiB.
  pub const MAX: Self = Self(16 << 20);

  /// A block of `bytes`, if the format allows it.
  pub fn new(bytes: u64) -> Option<Self> {
    let bytes = u32::try_from(bytes).ok()?;
    let allowed = Self::MIN.0..=Self::MAX.0;
    (bytes.is_power_of_two() && allowed.contains(&bytes)).then_some(Self(bytes))
  }

  /// Its bytes.
  pub const fn bytes(self) -> usize {
    self.0 as usize
  }

  /// Twice this size, up to [`BlockSize::MAX`].
  pub fn double(self) -> Option<Self> {
    Self::new(u64::from(self.0) * 2)
  }

  /// Bytes in a full group: one block per data shard.
  pub fn group_size(self, data_shards: usize) -> u64 {
    data_shards as u64 * u64::from(self.0)
  }
}

impl fmt::Display for BlockSize {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "{} MiB", self.0 >> 20)
  }
}

/// Byte ranges of the groups of a stored stream of `stored_len` bytes. Every
/// group but the last has `group_size` bytes; an empty stream has no groups.
pub fn group_ranges(stored_len: u64, group_size: u64) -> impl Iterator<Item = Range<u64>> {
  (0..group_count(stored_len, group_size))
    .filter_map(move |group| group_range(stored_len, group_size, group))
}

/// Number of groups of a stored stream of `stored_len` bytes.
pub fn group_count(stored_len: u64, group_size: u64) -> u64 {
  stored_len.div_ceil(group_size.max(1))
}

/// Byte range of group `group`, if the stream has it.
pub fn group_range(stored_len: u64, group_size: u64, group: u64) -> Option<Range<u64>> {
  let start = group
    .checked_mul(group_size)
    .filter(|start| *start < stored_len)?;
  Some(start..start.saturating_add(group_size).min(stored_len))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn groups_cover_the_stream_without_padding() {
    let full = BlockSize::MIN.group_size(10);
    let ranges: Vec<_> = group_ranges(2 * full + 5, full).collect();
    assert_eq!(
      ranges,
      vec![0..full, full..2 * full, 2 * full..2 * full + 5]
    );
    assert_eq!(group_ranges(0, full).count(), 0);
    assert_eq!(group_range(2 * full + 5, full, 3), None);
    assert_eq!(group_range(2 * full, full, 2), None);
  }

  #[test]
  fn blocks_are_powers_of_two_within_the_format() {
    for bytes in [0, 1 << 19, 3 << 20, 32 << 20, u64::MAX] {
      assert_eq!(BlockSize::new(bytes), None, "{bytes}");
    }
    assert_eq!(BlockSize::new(8 << 20).map(BlockSize::bytes), Some(8 << 20));
    assert_eq!(BlockSize::MAX.double(), None);
  }
}
