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

#[test]
fn two_files_with_one_path_keep_a_copy_each() -> TestResult {
  let dir = tempfile::tempdir()?;
  let store = Store::open(&dir.path().join("store"))?;
  let mut kept = Vec::new();
  for (name, owner) in [("first", CATALOG), ("second", PIN)] {
    let bytes = noise(3 << 20, name);
    let layout = add(&store, dir.path(), name, &bytes, owner)?;
    let content = layout.content_id();
    let source = dir.path().join(name);
    let path = store.pin_whole_file(owner, content, &source, Path::new("a/README.txt"))?;
    // A copy that is made again stays where it is.
    assert_eq!(
      store.pin_whole_file(owner, content, &source, Path::new("a/README.txt"))?,
      path
    );
    kept.push((owner, layout, bytes, path));
  }
  assert!(kept[0].3.ends_with("a/README.txt"));
  assert_ne!(kept[0].3, kept[1].3);
  for (_, layout, bytes, _) in &kept {
    assert_eq!(&rebuilt(&store, layout)?, bytes);
  }
  // A file whose name is a folder of another gets a place, too.
  let bytes = noise(3 << 20, "third");
  let layout = add(&store, dir.path(), "third", &bytes, PIN)?;
  let under = Path::new("a/README.txt/inner.txt");
  store.pin_whole_file(PIN, layout.content_id(), &dir.path().join("third"), under)?;
  assert_eq!(rebuilt(&store, &layout)?, bytes);

  store.release(CATALOG, kept[0].1.content_id())?;
  assert!(!kept[0].3.exists());
  assert_eq!(rebuilt(&store, &kept[1].1)?, kept[1].2);
  Ok(())
}

#[test]
fn a_damaged_shard_is_forgotten_and_can_be_stored_again() -> TestResult {
  let dir = tempfile::tempdir()?;
  let root = dir.path().join("store");
  let store = Store::open(&root)?;
  // One file has its shards in files of their own, the other in a pack.
  for (name, len) in [("large", 12 << 20), ("small", 100_000)] {
    let layout = add(&store, dir.path(), name, &noise(len, name), CATALOG)?;
    let damaged = id(layout.content_id(), 0, 0);
    let good = store.get_shard(damaged)?.ok_or("not held")?;
    let held = store.shards_of(layout.content_id())?.len();
    let path = if name == "large" {
      store.blob_path(blake3::hash(&good).as_bytes())
    } else {
      root.join("packs/0.pack")
    };
    let mut bytes = fs::read(&path)?;
    let at = bytes
      .windows(64)
      .position(|window| window == &good[..64])
      .ok_or("no shard")?;
    bytes[at] ^= 1;
    fs::write(&path, bytes)?;

    assert!(matches!(
      store.get_shard(damaged),
      Err(StoreError::Corrupt(_))
    ));
    assert_eq!(store.shards_of(layout.content_id())?.len(), held - 1);
    store.put_shard(CATALOG, damaged, &good)?;
    assert_eq!(store.get_shard(damaged)?, Some(good));
  }
  Ok(())
}

#[test]
fn a_reindex_that_cannot_read_a_layout_removes_nothing() -> TestResult {
  let dir = tempfile::tempdir()?;
  let root = dir.path().join("store");
  let store = Store::open(&root)?;
  let bytes = noise(12 << 20, "kept");
  let layout = add(&store, dir.path(), "kept", &bytes, CATALOG)?;
  let record = root.join("layouts").join(super::hex(&layout.id()?.0));
  let good = fs::read(&record)?;
  fs::write(&record, &good[..good.len() / 2])?;

  let report = store.reindex()?;
  assert_eq!((report.skipped_layouts, report.removed), (1, 0));
  fs::write(&record, good)?;
  store.reindex()?;
  assert_eq!(rebuilt(&store, &layout)?, bytes);
  Ok(())
}

#[test]
fn a_rebuild_of_the_index_that_did_not_end_starts_again() -> TestResult {
  let dir = tempfile::tempdir()?;
  let root = dir.path().join("store");
  let bytes = noise(12 << 20, "restored");
  let layout = add(
    &Store::open(&root)?,
    dir.path(),
    "restored",
    &bytes,
    CATALOG,
  )?;
  // As a rebuild leaves it that was stopped: an index with nothing in it.
  fs::remove_file(root.join("index.redb"))?;
  let layouts = root.join("layouts");
  fs::rename(&layouts, dir.path().join("away"))?;
  drop(Store::open(&root)?);
  fs::remove_dir(&layouts)?;
  fs::rename(dir.path().join("away"), &layouts)?;
  fs::write(root.join("index.rebuilding"), "")?;

  let store = Store::open(&root)?;
  assert_eq!(rebuilt(&store, &layout)?, bytes);
  assert!(!root.join("index.rebuilding").exists());
  Ok(())
}

#[test]
fn a_lost_layout_record_is_written_again() -> TestResult {
  let dir = tempfile::tempdir()?;
  let root = dir.path().join("store");
  let bytes = noise(12 << 20, "layout");
  let layout = add(&Store::open(&root)?, dir.path(), "layout", &bytes, CATALOG)?;
  let record = root.join("layouts").join(super::hex(&layout.id()?.0));
  // As after a power failure before its bytes reached the disk.
  fs::write(&record, "")?;

  let store = Store::open(&root)?;
  assert!(store.layout(layout.content_id())?.is_none());
  store.put_layout(&layout)?;
  drop(store);
  let store = Store::open(&root)?;
  assert_eq!(rebuilt(&store, &layout)?, bytes);
  Ok(())
}

#[test]
fn a_torn_pack_entry_hides_no_later_one() -> TestResult {
  let dir = tempfile::tempdir()?;
  let root = dir.path().join("store");
  add(
    &Store::open(&root)?,
    dir.path(),
    "one",
    &noise(90_000, "one"),
    CATALOG,
  )?;
  let pack = root.join("packs/0.pack");
  let mut bytes = fs::read(&pack)?;
  let whole = bytes.len();
  bytes.extend_from_within(..5_000);
  fs::write(&pack, &bytes)?;

  let store = Store::open(&root)?;
  assert_eq!(fs::metadata(&pack)?.len(), whole as u64);
  let later = noise(80_000, "later");
  let layout = add(&store, dir.path(), "later", &later, CATALOG)?;
  assert_eq!(store.reindex()?.missing_shards, 0);
  assert_eq!(rebuilt(&store, &layout)?, later);
  Ok(())
}

#[test]
fn a_compressed_file_outside_the_store_is_served_after_a_reindex() -> TestResult {
  let dir = tempfile::tempdir()?;
  let store = Store::open(&dir.path().join("store"))?;
  let bytes = text(3 << 20);
  let layout = add(&store, dir.path(), "linked.txt", &bytes, CATALOG)?;
  store.link_whole_file(CATALOG, layout.content_id(), &dir.path().join("linked.txt"))?;
  assert_eq!(store.reindex()?.missing_shards, 0);
  assert_eq!(rebuilt(&store, &layout)?, bytes);
  Ok(())
}
