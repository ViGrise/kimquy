//! Pacing of replication traffic to `healing.bandwidth`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Keeps the bytes spent since it was created at or below a rate, by
/// waiting after each spend until the average falls to the rate.
pub(super) struct Pace {
  /// Bytes per second; 0 for no limit.
  rate: u64,
  start: Instant,
  spent: AtomicU64,
}

impl Pace {
  pub(super) fn new(rate: u64) -> Self {
    Self {
      rate,
      start: Instant::now(),
      spent: AtomicU64::new(0),
    }
  }

  /// Counts `bytes` and waits as long as the average is above the rate.
  /// Work that runs side by side shares the rate.
  pub(super) async fn spend(&self, bytes: u64) {
    if self.rate == 0 {
      return;
    }
    let spent = self.spent.fetch_add(bytes, Ordering::Relaxed) + bytes;
    let due = Duration::from_secs_f64(spent as f64 / self.rate as f64);
    let elapsed = self.start.elapsed();
    if due > elapsed {
      tokio::time::sleep(due - elapsed).await;
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[tokio::test]
  async fn spending_waits_until_the_average_meets_the_rate() {
    let start = Instant::now();
    let pace = Pace::new(1 << 20);
    for _ in 0..3 {
      pace.spend(256 << 10).await;
    }
    assert!(
      start.elapsed() >= Duration::from_millis(740),
      "{:?}",
      start.elapsed()
    );

    let start = Instant::now();
    let unlimited = Pace::new(0);
    unlimited.spend(1 << 40).await;
    assert!(start.elapsed() < Duration::from_millis(100));
  }
}
