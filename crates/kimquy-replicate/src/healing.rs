//! Self-healing: what a holder does about a shard placement assigns it
//! that it lacks (`docs/replication.md`, "Self-healing").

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

/// The live shards of a group: shard indices that holders marked in
/// `counted` say they hold, with each holder covering at most one index, so
/// a node that holds several shards, such as a whole file, counts once. A
/// group survives losing nodes, so shards on one node are one shard of
/// durability. The indices come from a maximum matching of holders to the
/// indices they hold.
pub fn live(held: &[Option<BTreeSet<usize>>], counted: &[bool]) -> BTreeSet<usize> {
  let holders: Vec<&BTreeSet<usize>> = held
    .iter()
    .zip(counted)
    .filter(|&(_, &counted)| counted)
    .filter_map(|(set, _)| set.as_ref())
    .collect();
  // `owner[index]` is the holder an index is matched to.
  let mut owner: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
  for holder in 0..holders.len() {
    let mut seen = BTreeSet::new();
    augment(holder, &holders, &mut owner, &mut seen);
  }
  owner.into_keys().collect()
}

/// Finds an index for `holder`, moving earlier holders to other indices
/// they hold when that frees one (Kuhn's augmenting paths).
fn augment(
  holder: usize,
  holders: &[&BTreeSet<usize>],
  owner: &mut std::collections::BTreeMap<usize, usize>,
  seen: &mut BTreeSet<usize>,
) -> bool {
  for &index in holders[holder] {
    if !seen.insert(index) {
      continue;
    }
    let free = match owner.get(&index) {
      None => true,
      Some(&other) => augment(other, holders, owner, seen),
    };
    if free {
      owner.insert(index, holder);
      return true;
    }
  }
  false
}

/// Decides about shard `wanted` of a group. Holder 0 is this node.
/// `placed[i]` is the holder placement assigns shard `i`; `held[h]` is the
/// set of the group's shard indices holder `h` says it holds, or `None` when
/// it did not answer; `counted[h]` says whether holder `h` has proven itself
/// by an audit. A shard is fetched from any holder that has it. A group is
/// healthy while its live shards, the distinct indices counted holders
/// hold, reach `threshold`, or every placed shard when fewer holders than
/// that hold the catalog. Below that, one holder rebuilds: of the missing
/// indices whose holders answered, `turn` picks one, and its holder does. A
/// holder that answers and will not rebuild, such as one whose operator has
/// not approved the file, so holds the group up for one turn alone.
pub fn decide(
  placed: &[Option<usize>],
  wanted: usize,
  held: &[Option<BTreeSet<usize>>],
  counted: &[bool],
  threshold: usize,
  turn: u64,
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
  let live = live(held, counted);
  let target = threshold.min(placed.iter().flatten().count());
  if live.len() >= target {
    return Heal::Wait;
  }
  let answered = |h: usize| h == 0 || held.get(h).is_some_and(Option::is_some);
  let healers: Vec<usize> = placed
    .iter()
    .enumerate()
    .filter(|&(index, holder)| !live.contains(&index) && holder.is_some_and(answered))
    .map(|(index, _)| index)
    .collect();
  let healer = turn.checked_rem(healers.len() as u64);
  if healer.and_then(|healer| healers.get(healer as usize)) == Some(&wanted) {
    Heal::Rebuild
  } else {
    Heal::Wait
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_holder_of_several_shards_counts_once() {
    // A whole file on holder 0 holds all four shards; holder 1 holds one.
    let whole = sets(&[Some(&[0, 1, 2, 3]), Some(&[2])]);
    assert_eq!(live(&whole, &[true, true]).len(), 2);
    // Holder 1 holds only shard 0, which holder 0 also holds: still two.
    let overlap = sets(&[Some(&[0, 1]), Some(&[0])]);
    assert_eq!(live(&overlap, &[true, true]).len(), 2);
    // A holder that does not count adds nothing.
    assert_eq!(live(&whole, &[true, false]).len(), 1);
  }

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
    assert_eq!(
      decide(&placed, 0, &all_but_mine, &[true; 8], 7, 0),
      Heal::Wait
    );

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
    assert_eq!(
      decide(&placed, 0, &three_lost, &[true; 8], 7, 0),
      Heal::Rebuild
    );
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
    assert_eq!(
      decide(&placed_5, 5, &seen_by_5, &[true; 8], 7, 0),
      Heal::Wait
    );

    // A holder that has the shard is fetched from.
    let mut moved = three_lost;
    moved[2] = Some([0, 2].into_iter().collect());
    assert_eq!(decide(&placed, 0, &moved, &[true; 8], 7, 0), Heal::Fetch(2));
  }

  #[test]
  fn a_holder_that_will_not_rebuild_holds_a_group_up_for_one_turn() {
    // Holder 1 answers and never takes shard 0; this node lacks shard 1.
    let placed = [Some(1), Some(0), Some(2), Some(3)];
    let held = sets(&[Some(&[]), Some(&[]), Some(&[2]), Some(&[3])]);
    let turns = (0..4).map(|turn| decide(&placed, 1, &held, &[true; 4], 4, turn));
    assert_eq!(
      turns.collect::<Vec<_>>(),
      [Heal::Wait, Heal::Rebuild, Heal::Wait, Heal::Rebuild]
    );
  }

  #[test]
  fn claims_of_unproven_holders_do_not_keep_a_group_healthy() {
    // Holders 1 to 7 claim every shard but only holders 1 to 4 are proven.
    let placed: Vec<Option<usize>> = (0..8).map(Some).collect();
    let mut held = vec![Some(BTreeSet::new())];
    held.extend((1..8).map(|h| Some([h].into_iter().collect())));
    let counted = [true, true, true, true, true, false, false, false];
    assert_eq!(decide(&placed, 0, &held, &counted, 7, 0), Heal::Rebuild);
    // A proven or unproven holder that has the shard is fetched from.
    held[6] = Some([0, 6].into_iter().collect());
    assert_eq!(decide(&placed, 0, &held, &counted, 7, 0), Heal::Fetch(6));
  }

  #[test]
  fn with_few_holders_every_placed_shard_is_kept() {
    // Three holders for eight shards: the target is the three placed shards.
    let placed = [Some(0), Some(1), Some(2), None, None, None, None, None];
    let held = sets(&[Some(&[]), Some(&[1]), Some(&[2])]);
    assert_eq!(decide(&placed, 0, &held, &[true; 3], 7, 0), Heal::Rebuild);
  }
}
