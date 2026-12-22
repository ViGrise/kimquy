//! Format test vectors: ContentID, layout record and shard hashes for fixed
//! inputs. A failure means the on-disk or on-wire format changed, which needs
//! a format version bump, or that a pinned codec
//! (Reed-Solomon or libzstd) produces different bytes.

use std::collections::HashMap;
use std::error::Error;
use std::fs;
use std::io;
use std::path::PathBuf;

use kimquy_content::BlockSize;
use kimquy_erasure::{CodingParams, EncodeOptions, ShardId, ShardSink, encode_file};

struct Hashes(HashMap<(u32, u16), String>);

impl ShardSink for Hashes {
  fn put(&mut self, id: ShardId, shard: &[u8]) -> io::Result<()> {
    self.0.insert(
      (id.group, id.index),
      blake3::hash(shard).to_hex().to_string(),
    );
    Ok(())
  }
}

fn input(spec: &serde_json::Value) -> Result<Vec<u8>, Box<dyn Error>> {
  let len = spec["len"].as_u64().ok_or("len")? as usize;
  match spec["kind"].as_str().ok_or("kind")? {
    "blake3-xof" => {
      let mut bytes = vec![0u8; len];
      let seed = spec["seed"].as_str().ok_or("seed")?;
      blake3::Hasher::new()
        .update(seed.as_bytes())
        .finalize_xof()
        .fill(&mut bytes);
      Ok(bytes)
    }
    "repeat" => {
      let text = spec["text"].as_str().ok_or("text")?.as_bytes();
      Ok(text.iter().copied().cycle().take(len).collect())
    }
    other => Err(format!("unknown input kind {other}").into()),
  }
}

/// The options a vector sets; the rest keep their defaults.
fn options(spec: &serde_json::Value) -> Result<EncodeOptions, Box<dyn Error>> {
  let mut options = EncodeOptions::default();
  let count = |key: &str| spec[key].as_u64().map(|n| n as usize);
  if let (Some(data), Some(parity)) = (count("data"), count("parity")) {
    options.coding = CodingParams::new(data, parity)?;
  }
  options.block_size = spec["block_size"].as_u64().and_then(BlockSize::new);
  Ok(options)
}

#[test]
fn layout_vectors_match() -> Result<(), Box<dyn Error>> {
  let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/layout-v1.json");
  let vectors: serde_json::Value = serde_json::from_str(&fs::read_to_string(path)?)?;
  let dir = tempfile::tempdir()?;
  for vector in vectors.as_array().ok_or("vectors must be an array")? {
    let name = vector["name"].as_str().ok_or("name")?;
    let original = dir.path().join(name);
    fs::write(&original, input(&vector["input"])?)?;
    let mut hashes = Hashes(HashMap::new());
    let encoded = encode_file(
      &original,
      &dir.path().join(format!("{name}.zst")),
      &options(&vector["options"])?,
      &mut hashes,
    )?;
    let expected = &vector["expected"];
    let actual = serde_json::json!({
      "content_id": encoded.layout.content_id().to_string(),
      "stored_len": encoded.layout.stored_len(),
      "layout_id": encoded.layout.id()?.to_string(),
      "shards": expected["shards"].as_object().ok_or("shards")?.keys().map(|k| {
        let mut parts = k.split('/');
        let group: u32 = parts.next().and_then(|g| g.parse().ok()).unwrap_or(u32::MAX);
        let index: u16 = parts.next().and_then(|i| i.parse().ok()).unwrap_or(u16::MAX);
        (k.clone(), serde_json::Value::from(hashes.0.get(&(group, index)).cloned()))
      }).collect::<serde_json::Map<_, _>>(),
    });
    assert_eq!(&actual, expected, "vector {name}");
  }
  Ok(())
}
