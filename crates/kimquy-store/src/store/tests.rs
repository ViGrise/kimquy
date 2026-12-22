use std::error::Error;
use std::fs;
use std::path::Path;

use kimquy_content::{BlockSize, ContentId, HASH_LEN};

const BLOCK_SIZE: usize = BlockSize::MIN.bytes();
use kimquy_erasure::{EncodeOptions, LayoutRecord, ShardId, decode_file, encode_file};

use super::{Owner, Store, StoreError};

type TestResult = Result<(), Box<dyn Error>>;

const CATALOG: Owner = Owner([1; HASH_LEN]);
const PIN: Owner = Owner([2; HASH_LEN]);

fn noise(len: usize, seed: &str) -> Vec<u8> {
  let mut bytes = vec![0u8; len];
  blake3::Hasher::new()
    .update(seed.as_bytes())
    .finalize_xof()
    .fill(&mut bytes);
  bytes
}

fn text(len: usize) -> Vec<u8> {
  b"The Golden Turtle returned the sword to the lake. "
    .iter()
    .copied()
    .cycle()
    .take(len)
    .collect()
}

/// Encodes `bytes` into the store on behalf of `owner` and keeps its layout.
fn add(
  store: &Store,
  dir: &Path,
  name: &str,
  bytes: &[u8],
  owner: Owner,
) -> Result<LayoutRecord, Box<dyn Error>> {
  let original = dir.join(name);
  fs::write(&original, bytes)?;
  let encoded = encode_file(
    &original,
    &dir.join(format!("{name}.zst")),
    &EncodeOptions::default(),
    &mut store.sink(owner),
  )?;
  store.put_layout(&encoded.layout)?;
  Ok(encoded.layout)
}

fn rebuilt(store: &Store, layout: &LayoutRecord) -> Result<Vec<u8>, Box<dyn Error>> {
  let mut out = Vec::new();
  decode_file(layout, &mut &*store, &mut out)?;
  Ok(out)
}

fn id(content: ContentId, group: u32, index: u16) -> ShardId {
  ShardId {
    content_id: content,
    group,
    index,
  }
}

#[test]
fn a_file_stays_until_its_last_owner_releases_it_and_then_leaves_no_files() -> TestResult {
  let dir = tempfile::tempdir()?;
  let root = dir.path().join("store");
  let store = Store::open(&root)?;
  let bytes = noise(12 << 20, "owned");
  let layout = add(&store, dir.path(), "owned", &bytes, CATALOG)?;
  add(&store, dir.path(), "owned", &bytes, PIN)?;

  assert_eq!(store.release(CATALOG, layout.content_id())?, 0);
  assert_eq!(rebuilt(&store, &layout)?, bytes);
  assert!(store.release(PIN, layout.content_id())? > 0);
  assert_eq!(store.layout(layout.content_id())?, None);
  for folder in ["layouts", "owners", "shards"] {
    let files = walk_count(&root.join(folder))?;
    assert_eq!(files, 0, "{folder} still holds files");
  }
  Ok(())
}

fn walk_count(dir: &Path) -> std::io::Result<usize> {
  let mut count = 0;
  for entry in fs::read_dir(dir)? {
    let entry = entry?;
    count += if entry.file_type()?.is_dir() {
      walk_count(&entry.path())?
    } else {
      1
    };
  }
  Ok(count)
}

#[test]
fn identical_shards_of_two_files_are_stored_once_and_survive_either_release() -> TestResult {
  let dir = tempfile::tempdir()?;
  let store = Store::open(dir.path())?;
  let zeros = vec![0u8; BLOCK_SIZE];
  store.put_shard(CATALOG, id(ContentId([1; HASH_LEN]), 0, 0), &zeros)?;
  store.put_shard(CATALOG, id(ContentId([2; HASH_LEN]), 0, 0), &zeros)?;
  store.release(CATALOG, ContentId([1; HASH_LEN]))?;
  assert_eq!(
    store.get_shard(id(ContentId([2; HASH_LEN]), 0, 0))?,
    Some(zeros)
  );
  Ok(())
}

#[test]
fn reports_a_shard_whose_file_was_altered() -> TestResult {
  let dir = tempfile::tempdir()?;
  let store = Store::open(dir.path())?;
  let shard = vec![3u8; BLOCK_SIZE];
  store.put_shard(CATALOG, id(ContentId([1; HASH_LEN]), 0, 0), &shard)?;
  fs::write(store.blob_path(blake3::hash(&shard).as_bytes()), b"bit rot")?;
  assert!(matches!(
    store.get_shard(id(ContentId([1; HASH_LEN]), 0, 0)),
    Err(StoreError::Corrupt(_))
  ));
  Ok(())
}

#[test]
fn refuses_shards_and_layouts_that_disagree_with_the_layout_it_holds() -> TestResult {
  let dir = tempfile::tempdir()?;
  let store = Store::open(&dir.path().join("store"))?;
  let layout = add(&store, dir.path(), "a", &noise(1000, "a"), CATALOG)?;
  let wrong = store.put_shard(CATALOG, id(layout.content_id(), 0, 0), b"not this shard");
  assert!(matches!(wrong, Err(StoreError::Mismatch(_))));

  let original = dir.path().join("a");
  let other = EncodeOptions {
    coding: kimquy_erasure::CodingParams::new(4, 4)?,
    ..Default::default()
  };
  let mut discard = Vec::new();
  let encoded = encode_file(
    &original,
    &dir.path().join("a2.zst"),
    &other,
    &mut Collect(&mut discard),
  )?;
  assert!(matches!(
    store.put_layout(&encoded.layout),
    Err(StoreError::LayoutConflict(_))
  ));
  Ok(())
}

struct Collect<'a>(&'a mut Vec<ShardId>);

impl kimquy_erasure::ShardSink for Collect<'_> {
  fn put(&mut self, id: ShardId, _: &[u8]) -> std::io::Result<()> {
    self.0.push(id);
    Ok(())
  }
}

#[test]
fn a_pinned_whole_file_replaces_its_shards_and_serves_them() -> TestResult {
  let dir = tempfile::tempdir()?;
  let root = dir.path().join("store");
  let store = Store::open(&root)?;
  for (name, bytes) in [
    ("noise.bin", noise((21 << 20) + 9, "pin")),
    ("book.txt", text(5 << 20)),
  ] {
    let layout = add(&store, dir.path(), name, &bytes, CATALOG)?;
    let path = store.pin_whole_file(
      PIN,
      layout.content_id(),
      &dir.path().join(name),
      Path::new("library").join(name).as_path(),
    )?;
    assert_eq!(fs::read(&path)?, bytes);
    assert_eq!(rebuilt(&store, &layout)?, bytes, "{name}");
    let parity = id(layout.content_id(), 0, (layout.params().total() - 1) as u16);
    assert!(store.get_shard(parity)?.is_some());
  }
  assert_eq!(walk_count(&root.join("shards"))?, 0);
  Ok(())
}

#[test]
fn a_whole_file_that_changed_stops_serving_shards() -> TestResult {
  let dir = tempfile::tempdir()?;
  let store = Store::open(&dir.path().join("store"))?;
  let bytes = noise(3 << 20, "edit");
  let layout = add(&store, dir.path(), "edit", &bytes, CATALOG)?;
  let path = store.pin_whole_file(
    CATALOG,
    layout.content_id(),
    &dir.path().join("edit"),
    Path::new("edit"),
  )?;
  let mut edited = bytes.clone();
  edited[0] ^= 1;
  edited.push(0);
  fs::write(&path, edited)?;
  assert!(matches!(
    store.get_shard(id(layout.content_id(), 0, 0)),
    Err(StoreError::Corrupt(_))
  ));
  Ok(())
}

#[test]
fn rejects_whole_file_paths_outside_the_files_folder() -> TestResult {
  let dir = tempfile::tempdir()?;
  let store = Store::open(&dir.path().join("store"))?;
  let layout = add(&store, dir.path(), "x", b"x", CATALOG)?;
  for path in ["../escape", "/etc/passwd", "a/../../b", ""] {
    let result = store.pin_whole_file(
      CATALOG,
      layout.content_id(),
      &dir.path().join("x"),
      Path::new(path),
    );
    assert!(matches!(result, Err(StoreError::UnsafePath(_))), "{path}");
  }
  Ok(())
}

#[test]
fn losing_the_index_loses_nothing() -> TestResult {
  let dir = tempfile::tempdir()?;
  let root = dir.path().join("store");
  let (full, short, whole) = {
    let store = Store::open(&root)?;
    let full = (
      add(
        &store,
        dir.path(),
        "noise",
        &noise((12 << 20) + 5, "full"),
        CATALOG,
      )?,
      noise((12 << 20) + 5, "full"),
    );
    let short = (
      add(&store, dir.path(), "text", &text(3 << 20), CATALOG)?,
      text(3 << 20),
    );
    let whole_bytes = text(2 << 20);
    let whole_layout = add(&store, dir.path(), "whole.txt", &whole_bytes, CATALOG)?;
    store.pin_whole_file(
      PIN,
      whole_layout.content_id(),
      &dir.path().join("whole.txt"),
      Path::new("w/whole.txt"),
    )?;
    (full, short, (whole_layout, whole_bytes))
  };
  fs::remove_file(root.join("index.redb"))?;

  let store = Store::open(&root)?;
  for (layout, bytes) in [&full, &short, &whole] {
    assert_eq!(rebuilt(&store, layout)?, *bytes);
  }
  assert_eq!(store.owners_of(whole.0.content_id())?, vec![CATALOG, PIN]);
  assert_eq!(
    store.whole_file_path(whole.0.content_id())?,
    Some(root.join("files/w/whole.txt"))
  );

  let report = store.reindex()?;
  assert_eq!(
    (report.layouts, report.whole_files, report.missing_shards),
    (3, 1, 0)
  );
  assert!(report.unowned.is_empty());
  Ok(())
}

#[test]
fn compaction_rewrites_mostly_dead_packs_and_keeps_live_shards() -> TestResult {
  let dir = tempfile::tempdir()?;
  let root = dir.path().join("store");
  let store = Store::open(&root)?;
  let kept = add(&store, dir.path(), "kept", &text(1 << 20), CATALOG)?;
  for i in 0..5 {
    let layout = add(
      &store,
      dir.path(),
      &format!("gone{i}"),
      &noise(100_000 + i, "gone"),
      CATALOG,
    )?;
    store.release(CATALOG, layout.content_id())?;
  }
  let before = fs::metadata(root.join("packs/0.pack"))?.len();
  assert_eq!(store.compact_packs()?, 1);
  assert!(!root.join("packs/0.pack").exists());
  assert!(fs::metadata(root.join("packs/1.pack"))?.len() < before / 2);
  assert_eq!(rebuilt(&store, &kept)?, text(1 << 20));
  Ok(())
}
