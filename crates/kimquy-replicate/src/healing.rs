//! Self-healing: what a holder does about a shard placement assigns it
//! that it lacks (`docs/design.md`, section 5).

use std::collections::BTreeSet;

/// What to do about a missing assigned shard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heal {
  /// Fetch it from this holder, which has it.
  Fetch(usize),
  /// Leave it: the group has enough live shards, or another holder rebuilds it.
  Wait,
  /// Rebuild the group, keeping this shard and the other lost shards for
  /// their holders to fetch.
  Rebuild,
}

/// The default healing threshold: 90% of the shards of a group, rounded
/// down, and more than the data shards.
pub fn default_threshold(data: usize, total: usize) -> usize {
  (total * 9 / 10).max(data + 1).min(total)
}

/// Decides about shard `wanted` of a group. Holder 0 is this node.
/// `placed[i]` is the holder placement assigns shard `i`; `held[h]` is the
/// set of the group's shard indices holder `h` says it holds, or `None` when
/// it did not answer. A group is healthy while its live shards, the
/// distinct indices any holder holds, reach `threshold`, or every placed
/// shard when fewer holders than that hold the catalog. Below that, one
/// holder rebuilds: the holder of the lowest missing index among holders
/// that answered.
pub fn decide(
  placed: &[Option<usize>],
  wanted: usize,
  held: &[Option<BTreeSet<usize>>],
  threshold: usize,
) -> Heal {
  let has = |h: usize, index: usize| {
    held
      .get(h)
      .and_then(Option::as_ref)
      .is_some_and(|s| s.contains(&index))
  };
  if let Some(holder) = (1..held.len()).find(|&h| has(h, wanted)) {
    return Heal::Fetch(holder);
  }
  let live: BTreeSet<usize> = held.iter().flatten().flatten().copied().collect();
  let target = threshold.min(placed.iter().flatten().count());
  if live.len() >= target {
    return Heal::Wait;
  }
  let answered = |h: usize| h == 0 || held.get(h).is_some_and(Option::is_some);
  let healer = placed
    .iter()
    .enumerate()
    .find(|&(index, holder)| !live.contains(&index) && holder.is_some_and(answered))
    .map(|(index, _)| index);
  if healer == Some(wanted) {
    Heal::Rebuild
  } else {
    Heal::Wait
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn sets(held: &[Option<&[usize]>]) -> Vec<Option<BTreeSet<usize>>> {
    held
      .iter()
      .map(|s| s.map(|s| s.iter().copied().collect()))
      .collect()
  }

  #[test]
  fn one_holder_rebuilds_only_below_the_threshold() {
    // Eight shards on holders 0 to 7; this node (0) lacks shard 0.
    let placed: Vec<Option<usize>> = (0..8).map(Some).collect();
    let all_but_mine = sets(&[
      Some(&[]),
      Some(&[1]),
      Some(&[2]),
      Some(&[3]),
      Some(&[4]),
      Some(&[5]),
      Some(&[6]),
      Some(&[7]),
    ]);
    assert_eq!(decide(&placed, 0, &all_but_mine, 7), Heal::Wait);

    // Holders 5 and 6 are gone: 5 live shards, below 7.
    let three_lost = sets(&[
      Some(&[]),
      Some(&[1]),
      Some(&[2]),
      Some(&[3]),
      Some(&[4]),
      None,
      None,
      Some(&[7]),
    ]);
    assert_eq!(decide(&placed, 0, &three_lost, 7), Heal::Rebuild);
    // Holder 5 lacks shard 5 too, but leaves the rebuild to holder 0.
    let mut seen_by_5 = three_lost.clone();
    seen_by_5.swap(0, 5);
    seen_by_5[0] = Some(BTreeSet::new());
    seen_by_5[5] = Some(BTreeSet::new());
    let placed_5: Vec<Option<usize>> = (0..8)
      .map(|i| {
        Some(if i == 5 {
          0
        } else if i == 0 {
          5
        } else {
          i
        })
      })
      .collect();
    assert_eq!(decide(&placed_5, 5, &seen_by_5, 7), Heal::Wait);

    // A holder that has the shard is fetched from.
    let mut moved = three_lost;
    moved[2] = Some([0, 2].into_iter().collect());
    assert_eq!(decide(&placed, 0, &moved, 7), Heal::Fetch(2));
  }

  #[test]
  fn with_few_holders_every_placed_shard_is_kept() {
    // Three holders for eight shards: the target is the three placed shards.
    let placed = [Some(0), Some(1), Some(2), None, None, None, None, None];
    let held = sets(&[Some(&[]), Some(&[1]), Some(&[2])]);
    assert_eq!(decide(&placed, 0, &held, 7), Heal::Rebuild);
  }
}
