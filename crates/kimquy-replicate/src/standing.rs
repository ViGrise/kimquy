//! Standing: whether this node counts a holder's shards, from the audits it
//! ran itself. There is no global score (`docs/design.md`, section 8).

use std::collections::HashMap;

use crate::audit::FAILURES_BEFORE_LOST;

/// Seconds a holder that lost standing stays out of placement before it is
/// placed, and audited, again.
pub const LOST_FOR: u64 = 24 * 60 * 60;

#[derive(Debug, Clone, Copy, Default)]
struct Record {
  failures: u32,
  lost_at: Option<u64>,
  /// Whether the holder has passed an audit since it last lost standing.
  proven: bool,
}

/// Audit results per holder public key.
#[derive(Debug, Default)]
pub struct Standing(HashMap<[u8; 32], Record>);

impl Standing {
  /// Records an audit of `holder` at `now` (seconds since the Unix epoch).
  /// A pass clears earlier failures; [`FAILURES_BEFORE_LOST`] failures in a
  /// row take the holder's standing away.
  pub fn record(&mut self, holder: [u8; 32], passed: bool, now: u64) {
    let record = self.0.entry(holder).or_default();
    if passed {
      *record = Record {
        proven: true,
        ..Record::default()
      };
      return;
    }
    record.failures += 1;
    if record.failures >= FAILURES_BEFORE_LOST && record.lost_at.is_none() {
      record.lost_at = Some(now);
      record.proven = false;
    }
  }

  /// Takes `holder`'s standing at `now` for sending bytes that fail their
  /// hash. A holder checks every shard it reads against its hash, so a wrong
  /// shard means a faulty or hostile holder, and one is enough.
  pub fn misbehaved(&mut self, holder: [u8; 32], now: u64) {
    let record = self.0.entry(holder).or_default();
    record.failures = record.failures.max(FAILURES_BEFORE_LOST);
    record.proven = false;
    if record.lost_at.is_none() {
      record.lost_at = Some(now);
    }
  }

  /// Whether `holder` failed its last audit without losing standing yet, so
  /// it is challenged again.
  pub fn pending(&self, holder: &[u8; 32]) -> bool {
    self
      .0
      .get(holder)
      .is_some_and(|r| r.failures > 0 && r.lost_at.is_none())
  }

  /// Whether `holder` has passed an audit of this node, so the shards it
  /// says it holds count toward a group's live shards.
  pub fn proven(&self, holder: &[u8; 32]) -> bool {
    self.0.get(holder).is_some_and(|r| r.proven)
  }

  /// Whether `holder`'s shards count at `now`: it has not lost standing, or
  /// lost it more than [`LOST_FOR`] ago.
  pub fn counts(&mut self, holder: &[u8; 32], now: u64) -> bool {
    let Some(record) = self.0.get(holder) else {
      return true;
    };
    match record.lost_at {
      Some(at) if now < at + LOST_FOR => false,
      Some(_) => {
        self.0.remove(holder);
        true
      }
      None => true,
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn one_wrong_shard_takes_standing_for_a_day() {
    let mut standing = Standing::default();
    let holder = [2; 32];
    standing.record(holder, true, 100);
    standing.misbehaved(holder, 100);
    assert!(!standing.proven(&holder));
    assert!(!standing.counts(&holder, 100 + LOST_FOR - 1));
    assert!(standing.counts(&holder, 100 + LOST_FOR));
  }

  #[test]
  fn three_failures_in_a_row_take_standing_for_a_day() {
    let mut standing = Standing::default();
    let holder = [1; 32];
    standing.record(holder, false, 100);
    standing.record(holder, false, 100);
    standing.record(holder, true, 100);
    standing.record(holder, false, 100);
    standing.record(holder, false, 100);
    assert!(standing.counts(&holder, 100), "a pass in between resets");
    assert!(
      standing.proven(&holder),
      "a holder that passed once is proven"
    );
    standing.record(holder, false, 100);
    assert!(!standing.counts(&holder, 100 + LOST_FOR - 1));
    assert!(
      !standing.proven(&holder),
      "losing standing takes the proof away"
    );
    assert!(standing.counts(&holder, 100 + LOST_FOR));
  }
}
