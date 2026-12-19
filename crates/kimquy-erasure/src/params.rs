//! Reed-Solomon parameters of a group.

use std::fmt;

use reed_solomon_simd::ReedSolomonEncoder;

/// Data and parity shard counts of every group of a file. They change the
/// stored shards, so the layout record carries them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CodingParams {
  data: usize,
  parity: usize,
}

impl CodingParams {
  /// Parameters for a catalog that declares none: with every shard on a
  /// different node, a group survives losing 30% of its holders at once (see
  /// `docs/replication.md`, "Durability target").
  pub const DEFAULT: Self = Self {
    data: 10,
    parity: 30,
  };

  /// Checks and builds parameters the Reed-Solomon codec supports.
  pub fn new(data: usize, parity: usize) -> Result<Self, CodingParamsError> {
    if data == 0 {
      return Err(CodingParamsError::NoDataShards);
    }
    if parity == 0 {
      return Err(CodingParamsError::NoParityShards);
    }
    if !ReedSolomonEncoder::supports(data, parity) {
      return Err(CodingParamsError::Unsupported { data, parity });
    }
    Ok(Self { data, parity })
  }

  /// Data shards per group.
  pub fn data(&self) -> usize {
    self.data
  }

  /// Parity shards per group.
  pub fn parity(&self) -> usize {
    self.parity
  }

  /// Total shards per group.
  pub fn total(&self) -> usize {
    self.data + self.parity
  }

  /// Storage across the network relative to the stored stream.
  pub fn overhead(&self) -> f64 {
    self.total() as f64 / self.data as f64
  }

  /// Whether a group with `live` shards can still be reconstructed.
  pub fn is_recoverable(&self, live: usize) -> bool {
    live >= self.data
  }

  /// Checks a healing threshold (a replication parameter) against these
  /// parameters: it must lie above the data shard count, so a group is rebuilt
  /// while it can still be reconstructed, and at most the total.
  pub fn check_heal_threshold(&self, threshold: usize) -> Result<(), CodingParamsError> {
    if threshold <= self.data || threshold > self.total() {
      return Err(CodingParamsError::HealThresholdOutOfRange {
        data: self.data,
        total: self.total(),
        threshold,
      });
    }
    Ok(())
  }
}

impl Default for CodingParams {
  fn default() -> Self {
    Self::DEFAULT
  }
}

/// Why a set of coding parameters was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodingParamsError {
  /// The data shard count is zero.
  NoDataShards,
  /// The parity shard count is zero, so no shard could be lost.
  NoParityShards,
  /// The Reed-Solomon codec does not support this split.
  Unsupported {
    /// Data shards per group.
    data: usize,
    /// Parity shards per group.
    parity: usize,
  },
  /// The healing threshold is not above the data shard count or exceeds the total.
  HealThresholdOutOfRange {
    /// Data shards per group.
    data: usize,
    /// Total shards per group.
    total: usize,
    /// The rejected threshold.
    threshold: usize,
  },
}

impl fmt::Display for CodingParamsError {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Self::NoDataShards => write!(f, "coding needs at least one data shard"),
      Self::NoParityShards => write!(f, "coding needs at least one parity shard"),
      Self::Unsupported { data, parity } => {
        write!(
          f,
          "Reed-Solomon does not support {data} data with {parity} parity shards"
        )
      }
      Self::HealThresholdOutOfRange {
        data,
        total,
        threshold,
      } => write!(
        f,
        "healing threshold {threshold} must be above the data shard count {data} and at most \
         the total {total}"
      ),
    }
  }
}

impl std::error::Error for CodingParamsError {}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn default_params_pass_validation() {
    let d = CodingParams::DEFAULT;
    assert_eq!(CodingParams::new(d.data(), d.parity()), Ok(d));
    assert_eq!(d.check_heal_threshold(36), Ok(()));
  }

  #[test]
  fn rejects_healing_that_starts_only_after_a_group_is_lost() {
    let d = CodingParams::DEFAULT;
    assert!(matches!(
      d.check_heal_threshold(10),
      Err(CodingParamsError::HealThresholdOutOfRange { .. })
    ));
    assert!(matches!(
      d.check_heal_threshold(41),
      Err(CodingParamsError::HealThresholdOutOfRange { .. })
    ));
  }

  #[test]
  fn rejects_shard_counts_the_codec_cannot_hold() {
    assert_eq!(
      CodingParams::new(0, 6),
      Err(CodingParamsError::NoDataShards)
    );
    assert_eq!(
      CodingParams::new(10, 0),
      Err(CodingParamsError::NoParityShards)
    );
    assert!(matches!(
      CodingParams::new(60_000, 10_000),
      Err(CodingParamsError::Unsupported { .. })
    ));
  }
}
