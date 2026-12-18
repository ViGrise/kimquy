//! Acceptance test of content storage (`docs/design.md`, "Roadmap"): a file is grouped
//! and encoded with the default coding parameters, as many shards per group
//! as the parity count are deleted at random, and the file is rebuilt byte for
//! byte from what remains.

use std::error::Error;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;

use kimquy_content::{CodecChoice, CompressionOptions, ContentId};
use kimquy_erasure::{CodingParams, EncodeOptions, ShardId, ShardSink, decode_file, encode_file};
use kimquy_store::{Owner, Store};

const OWNER: Owner = Owner([1; 32]);

/// Small deterministic generator for choosing which shards to delete.
struct SplitMix(u64);

impl SplitMix {
  fn next(&mut self) -> u64 {
    self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = self.0;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
  }

  /// `count` distinct indices below `total`.
  fn pick(&mut self, total: usize, count: usize) -> Vec<usize> {
    let mut indices: Vec<usize> = (0..total).collect();
    for i in 0..count {
      let j = i + (self.next() % (total - i) as u64) as usize;
      indices.swap(i, j);
    }
    indices.truncate(count);
    indices
  }
}

fn write_noise(path: &Path, len: u64, seed: &str) -> io::Result<()> {
  let mut out = BufWriter::new(File::create(path)?);
  let mut xof = blake3::Hasher::new().update(seed.as_bytes()).finalize_xof();
  let mut buf = vec![0u8; 1 << 20];
  let mut left = len;
  while left > 0 {
    let n = left.min(buf.len() as u64) as usize;
    xof.fill(&mut buf[..n]);
    out.write_all(&buf[..n])?;
    left -= n as u64;
  }
  out.flush()
}

/// Encodes `original` into a store, deletes as many shards per group as the
/// parity count, rebuilds the file and checks it against the original.
fn roundtrip(original: &Path, compression: CompressionOptions) -> Result<(), Box<dyn Error>> {
  let dir = tempfile::tempdir()?;
  let store = Store::open(&dir.path().join("store"))?;
  let options = EncodeOptions {
    compression,
    ..Default::default()
  };
  let compressed = dir.path().join("stored.zst");
  let encoded = encode_file(original, &compressed, &options, &mut store.sink(OWNER))?;
  let layout = &encoded.layout;
  let params = layout.params();

  let mut rng = SplitMix(0x6b69_6d71_7579);
  for group in 0..layout.group_count() {
    for index in rng.pick(params.total(), params.parity()) {
      let id = ShardId {
        content_id: layout.content_id(),
        group: u32::try_from(group)?,
        index: u16::try_from(index)?,
      };
      assert!(store.remove_shard(id)?);
    }
  }
  assert_eq!(
    store.shards_of(layout.content_id())?.len(),
    layout.group_count() * params.data()
  );

  let rebuilt = dir.path().join("rebuilt");
  decode_file(layout, &mut &store, File::create(&rebuilt)?)?;
  assert_eq!(std::fs::read(&rebuilt)?, std::fs::read(original)?);
  Ok(())
}

#[test]
fn rebuilds_files_of_every_shape_after_losing_the_parity_count_of_shards_per_group()
-> Result<(), Box<dyn Error>> {
  let dir = tempfile::tempdir()?;
  let cases: [(&str, u64); 4] = [
    ("empty", 0),
    ("one-byte", 1),
    ("one-full-group", 10 << 20),
    ("three-groups", (25 << 20) + 3),
  ];
  for (name, len) in cases {
    let path = dir.path().join(name);
    write_noise(&path, len, name)?;
    roundtrip(&path, CompressionOptions::default())?;
  }

  let text = dir.path().join("text");
  std::fs::write(
    &text,
    b"The Golden Turtle returned the sword to the lake. ".repeat(250_000),
  )?;
  roundtrip(&text, CompressionOptions::default())?;
  roundtrip(
    &text,
    CompressionOptions {
      choice: CodecChoice::None,
      ..Default::default()
    },
  )?;
  Ok(())
}

/// Keeps only the shards that a random choice leaves alive in each group, so a
/// 10 GB run needs disk for the surviving shards only.
struct SurvivorSink<'a> {
  store: &'a Store,
  rng: SplitMix,
  keep: Vec<usize>,
  group: Option<u32>,
}

impl ShardSink for SurvivorSink<'_> {
  fn put(&mut self, id: ShardId, shard: &[u8]) -> io::Result<()> {
    if self.group != Some(id.group) {
      self.group = Some(id.group);
      let params = CodingParams::DEFAULT;
      self.keep = self.rng.pick(params.total(), params.data());
    }
    if self.keep.contains(&usize::from(id.index)) {
      self
        .store
        .put_shard(OWNER, id, shard)
        .map_err(io::Error::other)?;
    }
    Ok(())
  }
}

#[test]
#[ignore = "writes a 10 GB file and about 10 GB of shards; run with --ignored --release"]
fn rebuilds_a_10_gb_file_after_losing_30_of_40_shards_per_group() -> Result<(), Box<dyn Error>> {
  let dir = tempfile::tempdir()?;
  let original = dir.path().join("big");
  write_noise(&original, 10_000_000_000, "ten gigabytes")?;
  let store = Store::open(&dir.path().join("store"))?;
  let options = EncodeOptions {
    compression: CompressionOptions {
      choice: CodecChoice::None,
      ..Default::default()
    },
    ..Default::default()
  };
  let mut sink = SurvivorSink {
    store: &store,
    rng: SplitMix(10),
    keep: Vec::new(),
    group: None,
  };
  let encoded = encode_file(&original, &dir.path().join("unused"), &options, &mut sink)?;
  decode_file(&encoded.layout, &mut &store, io::sink())?;
  assert_eq!(encoded.layout.content_id(), ContentId::of_file(&original)?);
  Ok(())
}
