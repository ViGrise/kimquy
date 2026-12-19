//! Standing: whether this node counts a holder's shards, from the audits it
//! ran itself. There is no global score (`docs/design.md`, section 8).

use std::collections::{BTreeMap, HashMap};

use ciborium::Value;
use kimquy_content::cbor::{CborError, Fields, MapBuilder, canonical_bytes, decode_canonical};

use crate::audit::FAILURES_BEFORE_LOST;

/// Seconds a holder that lost standing stays out of placement before it is
/// placed, and audited, again.
pub const LOST_FOR: u64 = 24 * 60 * 60;

/// Version of the encoding nodes keep standing in between runs.
const VERSION: u64 = 1;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Record {
  failures: u32,
  lost_at: Option<u64>,
  /// Whether the holder has passed an audit since it last lost standing.
  proven: bool,
  /// When the holder first passed an audit without losing standing since.
  proven_since: Option<u64>,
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
      let since = record.proven_since.unwrap_or(now);
      *record = Record {
        proven: true,
        proven_since: Some(since),
        ..Record::default()
      };
      return;
    }
    record.failures += 1;
    if record.failures >= FAILURES_BEFORE_LOST && record.lost_at.is_none() {
      record.lost_at = Some(now);
      record.proven = false;
      record.proven_since = None;
    }
  }

  /// Takes `holder`'s standing at `now` for sending bytes that fail their
  /// hash. A holder checks every shard it reads against its hash, so a wrong
  /// shard means a faulty or hostile holder, and one is enough.
  pub fn misbehaved(&mut self, holder: [u8; 32], now: u64) {
    let record = self.0.entry(holder).or_default();
    record.failures = record.failures.max(FAILURES_BEFORE_LOST);
    record.proven = false;
    record.proven_since = None;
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

  /// Since when `holder` has passed this node's audits without losing
  /// standing. The span can only be earned by holding data through this
  /// node's own audits, so a new identity starts with none.
  pub fn proven_since(&self, holder: &[u8; 32]) -> Option<u64> {
    let record = self.0.get(holder).filter(|r| r.proven)?;
    record.proven_since
  }

  /// Every holder that counts as proven, with since when.
  pub fn all_proven(&self) -> BTreeMap<[u8; 32], u64> {
    let proven = self.0.keys().filter_map(|holder| {
      let since = self.proven_since(holder)?;
      Some((*holder, since))
    });
    proven.collect()
  }

  /// The standing at `now`, for a node to keep while it does not run.
  /// Holders whose lost standing ended are left out.
  pub fn encode(&mut self, now: u64) -> Vec<u8> {
    self
      .0
      .retain(|_, record| record.lost_at.is_none_or(|at| now < at + LOST_FOR));
    let sorted: BTreeMap<_, _> = self.0.iter().collect();
    let holders = sorted
      .into_iter()
      .map(|(holder, record)| {
        MapBuilder::new()
          .bytes("holder", holder)
          .uint("failures", u64::from(record.failures))
          .opt("lost_at", record.lost_at.map(Value::from))
          .bool("proven", record.proven)
          .opt("proven_since", record.proven_since.map(Value::from))
          .build()
      })
      .collect();
    let map = MapBuilder::new()
      .uint("version", VERSION)
      .uint("saved", now)
      .value("holders", Value::Array(holders));
    canonical_bytes(map.build()).unwrap_or_default()
  }

  /// The standing a node kept with [`Standing::encode`], as it counts at
  /// `now`. Nobody audited the holders while the node was away, so that time
  /// is taken from the span each has passed; after more than [`LOST_FOR`]
  /// they count again only once they pass another audit. `None` for bytes
  /// that are no standing.
  pub fn decode(bytes: &[u8], now: u64) -> Option<Self> {
    Self::read(bytes, now).ok().flatten()
  }

  fn read(bytes: &[u8], now: u64) -> Result<Option<Self>, CborError> {
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    if fields.uint("version")? != VERSION {
      return Ok(None);
    }
    let away = now.saturating_sub(fields.uint("saved")?);
    let mut standing = Self::default();
    for holder in fields.array("holders")? {
      let mut holder = Fields::new(holder)?;
      let record = Record {
        failures: u32::try_from(holder.uint("failures")?).unwrap_or(u32::MAX),
        lost_at: holder.uint_opt("lost_at")?,
        proven: holder.bool_opt("proven")? == Some(true) && away <= LOST_FOR,
        proven_since: holder
          .uint_opt("proven_since")?
          .map(|since| since.saturating_add(away).min(now)),
      };
      standing.0.insert(holder.hash("holder")?, record);
    }
    Ok(Some(standing))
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
  fn proven_since_counts_from_the_first_pass_and_ends_with_standing() {
    let mut standing = Standing::default();
    let holder = [3; 32];
    standing.record(holder, true, 100);
    standing.record(holder, false, 200);
    standing.record(holder, true, 300);
    assert_eq!(
      standing.proven_since(&holder),
      Some(100),
      "a failure in between keeps it"
    );
    for at in [400, 500, 600] {
      standing.record(holder, false, at);
    }
    assert_eq!(standing.proven_since(&holder), None);
    standing.record(holder, true, 100 + LOST_FOR + 700);
    assert_eq!(standing.proven_since(&holder), Some(100 + LOST_FOR + 700));
  }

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

  #[test]
  fn standing_outlives_a_restart_without_the_time_nobody_audited() {
    const DAY: u64 = 24 * 60 * 60;
    let (good, liar) = ([1; 32], [2; 32]);
    let mut standing = Standing::default();
    standing.record(good, true, 0);
    standing.misbehaved(liar, 10 * DAY);
    let kept = standing.encode(10 * DAY);

    let an_hour = 10 * DAY + 3_600;
    let mut soon = Standing::decode(&kept, an_hour).unwrap_or_default();
    assert_eq!(soon.proven_since(&good), Some(3_600));
    assert!(!soon.counts(&liar, an_hour), "a restart does not forgive");

    let mut later = Standing::decode(&kept, 15 * DAY).unwrap_or_default();
    assert!(!later.proven(&good), "nobody audited it for five days");
    later.record(good, true, 15 * DAY);
    assert_eq!(later.proven_since(&good), Some(5 * DAY));

    assert!(Standing::decode(b"damaged", 0).is_none());
  }
}
