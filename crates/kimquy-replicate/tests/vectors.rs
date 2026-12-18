//! Placement test vectors. A failure means placement changed, which moves
//! shards on every network and needs a new placement version and a
//! decision-log entry.

use std::error::Error;
use std::fs;
use std::path::PathBuf;

use kimquy_replicate::placement::{Holder, Limits, draw, neg_log2, place_group};
use serde_json::{Value, json};

#[test]
fn placement_vectors_match() -> Result<(), Box<dyn Error>> {
  let countries = ["VN", "VN", "VN", "US", "DE", "JP"];
  let holders: Vec<Holder> = (0u8..12)
    .map(|n| Holder {
      node: [n; 32],
      capacity: (u64::from(n) + 1) << 30,
      country: Some(countries[usize::from(n) % 6].into()),
      network: (n % 4 == 0).then(|| "AS64500".to_string()),
    })
    .collect();
  let limits = Limits {
    max_share_per_country: 50,
    max_share_per_network: 25,
  };
  let placed = |group: u32| -> Vec<Value> {
    place_group(&holders, &[0xab; 32], group, 8, limits)
      .into_iter()
      .map(|i| i.map_or(Value::Null, |i| json!(i)))
      .collect()
  };
  let logs: Vec<Value> = [1u64, 2, 0x8000_0000_0000_0000, u64::MAX]
    .iter()
    .map(|&x| json!([x.to_string(), neg_log2(x).to_string()]))
    .collect();
  let listed: Vec<Value> = holders
    .iter()
    .map(|h| {
      json!({
        "node": format!("{:02x}", h.node[0]).repeat(32),
        "capacity": h.capacity.to_string(),
        "country": h.country,
        "network": h.network,
      })
    })
    .collect();
  let actual = json!({
    "neg_log2": logs,
    "draw": draw(&[1; 32], &[2; 32], 70_000, 39).to_string(),
    "holders": listed,
    "limits": {"max_share_per_country": 50, "max_share_per_network": 25},
    "content": "ab".repeat(32),
    "shards": 8,
    "groups": {"0": placed(0), "1": placed(1), "70000": placed(70_000)},
  });
  let path =
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/placement-v1.json");
  let expected: Value = serde_json::from_str(&fs::read_to_string(path)?)?;
  assert_eq!(
    actual,
    expected,
    "actual vectors:\n{}",
    serde_json::to_string_pretty(&actual)?
  );
  Ok(())
}
