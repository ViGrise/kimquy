//! Weighted rendezvous placement: which holder keeps each shard of a group.
//!
//! Every node that knows a catalog's holders computes the same placement,
//! so finding a shard needs no lookup per file, and a holder joining or
//! leaving moves mostly the shards it gains or loses. The computation uses
//! integers only, so every implementation and platform gets the same result.
//!
//! For shard `index` of group `group` of file `content`, each holder draws
//! `x`, the first 8 bytes, little-endian, of
//! `BLAKE3-derive-key("kimquy-placement-v1", NodeID ‖ ContentID ‖ group as 4
//! bytes big-endian ‖ index as 2 bytes big-endian)`, and scores
//! `capacity / L`, where `L` is `-log2(max(x, 1) / 2^64)` in fixed point
//! with 32 fractional bits ([`neg_log2`]). This is the classic weighted
//! rendezvous score `w / -ln(u)`, whose base of logarithm only scales every
//! score by the same factor. Shards are assigned in index order, each to the
//! highest-scoring holder that holds no shard of the group yet and keeps
//! within the diversity limits; equal scores go to the higher NodeID.

/// Derive-key context of placement draws.
const CONTEXT: &str = "kimquy-placement-v1";
/// Fractional bits of [`neg_log2`].
const FRACTION_BITS: u32 = 32;

/// A holder as placement sees it: from its holder record for the catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holder {
  /// The holder's NodeID.
  pub node: [u8; 32],
  /// Bytes it gives the catalog; its weight. A holder with 0 gets no shard.
  pub capacity: u64,
  /// Country the holder counts under, for the diversity limit.
  pub country: Option<String>,
  /// Network (autonomous system) the holder counts under.
  pub network: Option<String>,
}

/// Diversity limits of a catalog, in percent of a group's shards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
  /// `placement.max_share_per_country`.
  pub max_share_per_country: u8,
  /// `placement.max_share_per_network`.
  pub max_share_per_network: u8,
}

impl Default for Limits {
  fn default() -> Self {
    Self {
      max_share_per_country: 25,
      max_share_per_network: 25,
    }
  }
}

/// Most shards of a group of `shards` one country or network may hold:
/// `percent` of them, rounded down, and at least one.
fn cap(shards: usize, percent: u8) -> usize {
  (shards * usize::from(percent.min(100)) / 100).max(1)
}

/// `-log2(max(x, 1) / 2^64)` with [`FRACTION_BITS`] fractional bits,
/// rounded down in each step of the binary logarithm algorithm: in
/// `(0, 64]` before scaling.
pub fn neg_log2(x: u64) -> u64 {
  let x = x.max(1);
  let shift = x.leading_zeros();
  // x / 2^64 = y / 2^(shift + 1), with y in [1, 2) as a Q62 fixed-point number.
  let mut y = u128::from(x << shift) >> 1;
  let one = 1u128 << 62;
  let mut log = 0u64;
  for _ in 0..FRACTION_BITS {
    y = (y * y) >> 62;
    log <<= 1;
    if y >= 2 * one {
      y >>= 1;
      log |= 1;
    }
  }
  (u64::from(shift) + 1) * (1 << FRACTION_BITS) - log
}

/// The draw of `node` for one shard.
pub fn draw(node: &[u8; 32], content: &[u8; 32], group: u32, index: u16) -> u64 {
  let mut hasher = blake3::Hasher::new_derive_key(CONTEXT);
  hasher.update(node);
  hasher.update(content);
  hasher.update(&group.to_be_bytes());
  hasher.update(&index.to_be_bytes());
  let mut first = [0; 8];
  first.copy_from_slice(&hasher.finalize().as_bytes()[..8]);
  u64::from_le_bytes(first)
}

/// Places the `shards` shards of group `group` of `content` on `holders`.
/// Entry `i` is the index in `holders` of shard `i`'s holder, or `None` when
/// no holder can take it within the limits.
pub fn place_group(
  holders: &[Holder],
  content: &[u8; 32],
  group: u32,
  shards: u16,
  limits: Limits,
) -> Vec<Option<usize>> {
  let country_cap = cap(usize::from(shards), limits.max_share_per_country);
  let network_cap = cap(usize::from(shards), limits.max_share_per_network);
  let mut taken = vec![false; holders.len()];
  let mut placed = Vec::with_capacity(usize::from(shards));
  for index in 0..shards {
    let within = |holder: &Holder| {
      let count = |pick: &dyn Fn(&Holder) -> Option<&String>, value: &String| {
        placed
          .iter()
          .flatten()
          .filter(|&&i: &&usize| pick(&holders[i]) == Some(value))
          .count()
      };
      holder
        .country
        .as_ref()
        .is_none_or(|c| count(&|h| h.country.as_ref(), c) < country_cap)
        && holder
          .network
          .as_ref()
          .is_none_or(|n| count(&|h| h.network.as_ref(), n) < network_cap)
    };
    let mut best: Option<(usize, u64)> = None;
    for (i, holder) in holders.iter().enumerate() {
      if taken[i] || holder.capacity == 0 || !within(holder) {
        continue;
      }
      let length = neg_log2(draw(&holder.node, content, group, index));
      let better = match best {
        None => true,
        Some((b, best_length)) => {
          // capacity / length > best capacity / best length, without division.
          let ours = u128::from(holder.capacity) * u128::from(best_length);
          let theirs = u128::from(holders[b].capacity) * u128::from(length);
          ours > theirs || (ours == theirs && holder.node > holders[b].node)
        }
      };
      if better {
        best = Some((i, length));
      }
    }
    if let Some((i, _)) = best {
      taken[i] = true;
    }
    placed.push(best.map(|(i, _)| i));
  }
  placed
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn neg_log2_matches_the_logarithm() {
    let scale = f64::from(1u32 << 16) * f64::from(1u32 << 16);
    for x in [
      1u64,
      2,
      3,
      1 << 20,
      0x8000_0000_0000_0000,
      0xdead_beef_cafe,
      u64::MAX,
    ] {
      let exact = -((x as f64) / 2f64.powi(64)).log2();
      let fixed = neg_log2(x) as f64 / scale;
      assert!((exact - fixed).abs() < 1e-8, "{x}: {exact} vs {fixed}");
    }
  }

  fn holder(n: u8, capacity: u64, country: &str) -> Holder {
    Holder {
      node: *blake3::hash(&[n]).as_bytes(),
      capacity,
      country: Some(country.into()),
      network: None,
    }
  }

  #[test]
  fn shards_follow_capacity_and_respect_limits() {
    // 30 holders in VN, 30 spread over other countries.
    let mut holders: Vec<Holder> = (0..30).map(|n| holder(n, 1 << 30, "VN")).collect();
    let others = ["US", "DE", "JP", "BR", "KE", "FR"];
    holders.extend((30..60).map(|n| holder(n, 1 << 30, others[usize::from(n) % 6])));
    let mut per_country = std::collections::HashMap::new();
    for group in 0..50 {
      let placed = place_group(&holders, &[7; 32], group, 40, Limits::default());
      let chosen: Vec<usize> = placed.iter().flatten().copied().collect();
      assert_eq!(chosen.len(), 40, "every shard placed");
      let mut unique = chosen.clone();
      unique.sort_unstable();
      unique.dedup();
      assert_eq!(unique.len(), 40, "one shard per holder");
      for &i in &chosen {
        *per_country
          .entry((group, holders[i].country.clone()))
          .or_insert(0) += 1;
      }
    }
    assert!(per_country.values().all(|&n| n <= 10));

    // A holder with ten times the capacity takes shards far more often.
    let mut weighted: Vec<Holder> = (0..80).map(|n| holder(n, 1 << 30, "VN")).collect();
    weighted[0].capacity = 10 << 30;
    let limits = Limits {
      max_share_per_country: 100,
      max_share_per_network: 100,
    };
    let (mut big, mut small) = (0, 0);
    for group in 0..400 {
      let placed = place_group(&weighted, &[9; 32], group, 10, limits);
      big += usize::from(placed.contains(&Some(0)));
      small += usize::from(placed.contains(&Some(1)));
    }
    assert!(big > 3 * small, "big {big}, small {small}");
  }

  #[test]
  fn a_leaving_holder_moves_only_a_few_shards() {
    let holders: Vec<Holder> = (0..60).map(|n| holder(n, 1 << 30, "VN")).collect();
    let limits = Limits {
      max_share_per_country: 100,
      max_share_per_network: 100,
    };
    let mut moved = 0;
    for group in 0..100 {
      let before = place_group(&holders, &[3; 32], group, 40, limits);
      let gone = before[0].unwrap_or(0);
      let rest: Vec<Holder> = holders
        .iter()
        .enumerate()
        .filter(|&(i, _)| i != gone)
        .map(|(_, h)| h.clone())
        .collect();
      let after = place_group(&rest, &[3; 32], group, 40, limits);
      let node = |list: &[Holder], i: Option<usize>| i.map(|i| list[i].node);
      moved += (0..40)
        .filter(|&s| node(&holders, before[s]) != node(&rest, after[s]))
        .count();
    }
    // The departed holder's shard must move; on average few others do.
    assert!(moved < 100 * 4, "moved {moved}");
  }
}
