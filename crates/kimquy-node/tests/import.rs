//! A node takes listed files from a folder without the network.

use std::error::Error;
use std::fs;

use kimquy_catalog::License;
use kimquy_node::{Commands, FileInfo, Imported, Node, NodeConfig, Reply, Request};

type TestResult = Result<(), Box<dyn Error>>;

fn noise(seed: u8, len: usize) -> Vec<u8> {
  let mut bytes = vec![0; len];
  blake3::Hasher::new()
    .update(&[seed])
    .finalize_xof()
    .fill(&mut bytes);
  bytes
}

#[tokio::test(flavor = "multi_thread")]
async fn an_offline_import_takes_only_listed_files_the_node_may_hold() -> TestResult {
  let publisher_folder = tempfile::tempdir()?;
  let reader_folder = tempfile::tempdir()?;
  let originals = tempfile::tempdir()?;
  let drive = tempfile::tempdir()?;

  let publisher = Node::start(
    publisher_folder.path(),
    NodeConfig::parse(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n\n[storage]\nquota = \"1 GiB\"\n",
    )?,
  )
  .await?;
  let catalog = publisher.publisher().create_catalog(
    "Ảnh",
    "takedown@example.org",
    Default::default(),
    &originals.path().join("recovery.key"),
  )?;
  let publish = |name: &str, bytes: &[u8], license: License| -> Result<_, Box<dyn Error>> {
    let path = originals.path().join(name);
    fs::write(&path, bytes)?;
    Ok(publisher.publisher().publish_file(
      catalog,
      &path,
      FileInfo {
        path: name.into(),
        title: name.into(),
        media_type: None,
        license,
        attribution: None,
        sources: vec![],
      },
    )?)
  };
  let open = publish(
    "open.bin",
    &noise(1, 200_000),
    License::Spdx("CC0-1.0".into()),
  )?;
  let own = publish("own.bin", &noise(2, 150_000), License::OwnWork)?;
  publisher.upkeep().await?;

  // The reader follows the catalog without holding content, then stops.
  let metadata_only = format!(
    "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\nseeds = [\"{}\"]\n\n[catalog.\"{catalog}\"]\nstorage.quota = 0\n",
    publisher.network().invite()?
  );
  let reader = Node::start(reader_folder.path(), NodeConfig::parse(&metadata_only)?).await?;
  reader.upkeep().await?;
  reader.shutdown().await?;
  publisher.shutdown().await?;

  // A drive holds both files, a file of the same size as one of them, an
  // unrelated file and a link. Own work is not even read: licenses.allow
  // leaves it out.
  fs::create_dir(drive.path().join("nested"))?;
  fs::write(
    drive.path().join("nested").join("copy.bin"),
    noise(1, 200_000),
  )?;
  fs::write(drive.path().join("own.bin"), noise(2, 150_000))?;
  fs::write(drive.path().join("same-size.bin"), noise(3, 200_000))?;
  fs::write(drive.path().join("other.txt"), b"not listed")?;
  #[cfg(unix)]
  std::os::unix::fs::symlink(
    drive.path().join("nested").join("copy.bin"),
    drive.path().join("link.bin"),
  )?;

  // As `lost+found` on a drive: a folder of somebody else.
  let private = drive.path().join("lost+found");
  fs::create_dir(&private)?;
  #[cfg(unix)]
  fs::set_permissions(
    &private,
    std::os::unix::fs::PermissionsExt::from_mode(0o000),
  )?;
  // The system's administrator reads it all the same.
  let locked = fs::read_dir(&private).is_err();

  let with_quota = metadata_only.replace("storage.quota = 0", "storage.quota = \"1 GiB\"");
  let commands = Commands::open(reader_folder.path(), NodeConfig::parse(&with_quota)?)?;
  let reply = commands.apply(Request::Import {
    folder: drive.path().to_path_buf(),
  })?;
  assert_eq!(
    reply,
    Reply::Imported(Imported {
      hashed: 2,
      imported: 1,
      mismatched: 0,
      unreadable: u64::from(locked),
    })
  );
  #[cfg(unix)]
  fs::set_permissions(
    &private,
    std::os::unix::fs::PermissionsExt::from_mode(0o700),
  )?;
  drop(commands);
  let store = kimquy_store::Store::open(reader_folder.path())?;
  assert!(store.whole_file_path(open)?.is_some());
  assert_eq!(
    store
      .get_shard(kimquy_erasure::ShardId {
        content_id: open,
        group: 0,
        index: 39,
      })?
      .map(|s| blake3::hash(&s)),
    store
      .layout(open)?
      .and_then(|l| l.shard_hash(0, 39).copied())
      .map(blake3::Hash::from_bytes)
  );
  assert!(
    store.whole_file_path(own)?.is_none(),
    "own work is not taken unless licenses.allow lists it"
  );
  Ok(())
}
