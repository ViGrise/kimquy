//! Which shards of a file a node holds, as runs of groups.
//!
//! A node with the whole file holds the same shards of every group, which is
//! one run however long the file is; a holder of single shards has a run for
//! each group or so. A list covers the groups up to [`HeldShards::next`], so
//! a file with very many groups is listed in parts.

use crate::CodingParams;

/// Groups in a row of which a node holds the same shards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldRun {
  /// The first group.
  pub first: u32,
  /// How many groups; at least 1.
  pub count: u32,
  /// The shard indices held of each of them, ascending; at least one.
  pub indices: Vec<u16>,
}

impl HeldRun {
  /// The group after the last.
  pub fn end(&self) -> u64 {
    u64::from(self.first) + u64::from(self.count)
  }
}

/// The shards of a file a node holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeldShards {
  runs: Vec<HeldRun>,
  next: Option<u32>,
}

impl HeldShards {
  /// Every shard of `groups` groups from group `first` on.
  pub fn whole(first: u32, groups: u32, params: CodingParams) -> Self {
    let run = HeldRun {
      first,
      count: groups,
      indices: (0..params.total() as u16).collect(),
    };
    Self {
      runs: Vec::from_iter((groups > 0).then_some(run)),
      next: None,
    }
  }

  /// The shards `(group, index)` in ascending order.
  pub fn from_sorted(shards: impl IntoIterator<Item = (u32, u16)>) -> Self {
    let mut held = Self::default();
    let mut current: Option<HeldRun> = None;
    for (group, index) in shards {
      match &mut current {
        Some(run) if run.first == group => run.indices.push(index),
        _ => {
          held.runs_push(current.take());
          current = Some(HeldRun {
            first: group,
            count: 1,
            indices: vec![index],
          });
        }
      }
    }
    held.runs_push(current);
    held
  }

  /// The list a peer sent, when its runs are well-formed: in order, apart,
  /// and before `next`.
  pub fn from_runs(runs: Vec<HeldRun>, next: Option<u32>) -> Option<Self> {
    let mut end = 0;
    for run in &runs {
      let ordered = run.indices.windows(2).all(|pair| pair[0] < pair[1]);
      if run.count == 0 || run.indices.is_empty() || !ordered || u64::from(run.first) < end {
        return None;
      }
      end = run.end();
    }
    let within = end <= next.map_or(1 << 32, u64::from);
    within.then_some(Self { runs, next })
  }

  /// Adds a run after the others, or lengthens the last one with it.
  fn runs_push(&mut self, run: Option<HeldRun>) {
    let Some(run) = run else {
      return;
    };
    match self.runs.last_mut() {
      Some(last) if last.end() == u64::from(run.first) && last.indices == run.indices => {
        last.count += run.count;
      }
      _ => self.runs.push(run),
    }
  }

  /// The runs, in order.
  pub fn runs(&self) -> &[HeldRun] {
    &self.runs
  }

  /// The first group this list does not cover, when it is only a part.
  pub fn next(&self) -> Option<u32> {
    self.next
  }

  /// Ends the list before group `next`.
  pub fn cut(&mut self, next: u32) {
    if self.next.is_some_and(|covered| covered <= next) {
      return;
    }
    self.next = Some(next);
    self.runs.retain(|run| run.first < next);
    if let Some(last) = self.runs.last_mut() {
      last.count = last.count.min(next - last.first);
    }
  }

  /// Appends the part that follows this one.
  pub fn append(&mut self, part: Self) {
    for run in part.runs {
      self.runs_push(Some(run));
    }
    self.next = part.next;
  }

  /// The shards in this list, in `other` or in both, up to the group that
  /// both cover.
  pub fn union(mut self, mut other: Self) -> Self {
    if let Some(next) = self.next.into_iter().chain(other.next).min() {
      self.cut(next);
      other.cut(next);
    }
    if other.runs.is_empty() {
      return self;
    }
    if self.runs.is_empty() {
      return other;
    }
    let mut edges: Vec<u64> = self
      .runs
      .iter()
      .chain(&other.runs)
      .flat_map(|run| [u64::from(run.first), run.end()])
      .collect();
    edges.sort_unstable();
    edges.dedup();
    let mut union = Self {
      runs: Vec::new(),
      next: self.next,
    };
    for edge in edges.windows(2) {
      let first = edge[0] as u32;
      let mut indices = [self.of_group(first), other.of_group(first)].concat();
      indices.sort_unstable();
      indices.dedup();
      union.runs_push((!indices.is_empty()).then_some(HeldRun {
        first,
        count: (edge[1] - edge[0]) as u32,
        indices,
      }));
    }
    union
  }

  /// The shard indices held of `group`, ascending.
  pub fn of_group(&self, group: u32) -> &[u16] {
    let after = self.runs.partition_point(|run| run.first <= group);
    match self.runs[..after].last() {
      Some(run) if u64::from(group) < run.end() => &run.indices,
      _ => &[],
    }
  }

  /// Whether no shard is held.
  pub fn is_empty(&self) -> bool {
    self.runs.is_empty()
  }

  /// How many shards are held.
  pub fn len(&self) -> u64 {
    self
      .runs
      .iter()
      .map(|run| u64::from(run.count) * run.indices.len() as u64)
      .sum()
  }

  /// The `(group, index)` of shard number `at` in the list.
  pub fn nth(&self, mut at: u64) -> Option<(u32, u16)> {
    for run in &self.runs {
      let each = run.indices.len() as u64;
      let shards = u64::from(run.count) * each;
      if at < shards {
        let group = run.first + (at / each) as u32;
        return Some((group, run.indices[(at % each) as usize]));
      }
      at -= shards;
    }
    None
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::collections::BTreeSet;

  type Shards = BTreeSet<(u32, u16)>;

  fn draws(seed: u32) -> Shards {
    (0..60u32)
      .filter_map(|n| {
        let hash = blake3::hash(&[seed.to_le_bytes(), n.to_le_bytes()].concat());
        let bytes = hash.as_bytes();
        // Dense at the start, so runs of several groups come up.
        (bytes[0] > 40).then_some((n / 3, u16::from(bytes[1] % 2)))
      })
      .collect()
  }

  fn shards(held: &HeldShards) -> Shards {
    (0..held.len()).filter_map(|at| held.nth(at)).collect()
  }

  #[test]
  fn lists_keep_every_shard_through_cuts_and_unions() -> Result<(), &'static str> {
    for seed in 0..200 {
      let (a, b) = (draws(2 * seed), draws(2 * seed + 1));
      let list = |shards: &Shards| HeldShards::from_sorted(shards.iter().copied());
      assert_eq!(shards(&list(&a)), a);
      for group in 0..21 {
        let expected: Vec<u16> = a.iter().filter(|s| s.0 == group).map(|s| s.1).collect();
        assert_eq!(list(&a).of_group(group), expected);
      }
      let both: Shards = a.union(&b).copied().collect();
      let union = list(&a).union(list(&b));
      assert_eq!(shards(&union), both);
      assert_eq!(union, list(&both), "runs are as long as they can be");

      // A cut list and the part after it make the whole again.
      let at = seed % 21;
      let mut first = list(&a);
      first.cut(at);
      let before: Shards = both.iter().filter(|s| s.0 < at).copied().collect();
      assert_eq!(shards(&first.clone().union(list(&b))), before);
      let after = HeldShards::from_sorted(a.iter().filter(|s| s.0 >= at).copied());
      let runs = first.runs().to_vec();
      let mut whole = HeldShards::from_runs(runs, first.next()).ok_or("refused")?;
      whole.append(after);
      assert_eq!(whole, list(&a));
    }
    Ok(())
  }

  #[test]
  fn a_whole_file_is_one_run() -> Result<(), crate::CodingParamsError> {
    let whole = HeldShards::whole(0, 1_000_000, CodingParams::DEFAULT);
    assert_eq!((whole.runs().len(), whole.len()), (1, 40_000_000));
    assert_eq!(whole.nth(39_999_999), Some((999_999, 39)));
    Ok(())
  }

  #[test]
  fn malformed_lists_are_refused() {
    let run = |first, count, indices: &[u16]| HeldRun {
      first,
      count,
      indices: indices.to_vec(),
    };
    for runs in [
      vec![run(0, 0, &[1])],
      vec![run(0, 1, &[])],
      vec![run(0, 1, &[2, 1])],
      vec![run(0, 3, &[1]), run(2, 1, &[1])],
      vec![run(u32::MAX, 2, &[1])],
    ] {
      assert_eq!(HeldShards::from_runs(runs.clone(), None), None, "{runs:?}");
    }
    assert_eq!(
      HeldShards::from_runs(vec![run(4, 2, &[1])], Some(5)),
      None,
      "a run past the end of the part"
    );
  }
}
