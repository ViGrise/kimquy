//! A publish folder: the node publishes licensed files from where they are,
//! keeps unlicensed and ignored files out, publishes edits as new versions
//! that keep the old ones, and leaves the operator's files alone.

mod common;

use std::error::Error;
use std::fs;
use std::path::Path;
use std::time::Duration;

use kimquy_catalog::{CatalogId, License, PublisherParams, RemovalReason};
use kimquy_erasure::CodingParams;
use kimquy_node::{FolderReport, Node, NodeConfig};

type TestResult = Result<(), Box<dyn Error>>;

fn config(folder: &Path, catalog: CatalogId, seeds: &str) -> Result<NodeConfig, Box<dyn Error>> {
  Ok(NodeConfig::parse(&format!(
    "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\nseeds = [{seeds}]\n\n[storage]\nquota = \"1 GiB\"\n\n[[folder]]\npath = \"{}\"\ncatalog = \"{catalog}\"\n",
    folder.display()
  ))?)
}

fn report(folders: &[FolderReport]) -> Result<&FolderReport, Box<dyn Error>> {
  let report = folders.first().ok_or("no folder report")?;
  assert_eq!(report.error, None);
  Ok(report)
}

fn licensed(path: &Path, text: &str) -> Result<(), Box<dyn Error>> {
  fs::write(path, text)?;
  let mut sidecar = path.as_os_str().to_owned();
  sidecar.push(".kimquy.toml");
  fs::write(sidecar, "license = \"CC0-1.0\"\ntitle = \"Truyện Kiều\"\n")?;
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_publish_folder_publishes_licensed_files_from_where_they_are() -> TestResult {
  let work = tempfile::tempdir()?;
  let data = work.path().join("data");
  fs::create_dir_all(data.join("poems"))?;
  let store = tempfile::tempdir()?;

  // The catalog exists before the folder names it.
  let catalog = {
    let node = Node::start(
      store.path(),
      NodeConfig::parse("[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n")?,
    )
    .await?;
    let catalog = node.publisher().create_catalog(
      "Thơ",
      "takedown@example.org",
      PublisherParams {
        coding: Some(CodingParams::new(2, 2)?),
        ..PublisherParams::default()
      },
      &work.path().join("recovery.key"),
    )?;
    node.shutdown().await?;
    catalog
  };
  let kieu = data.join("poems/kieu.txt");
  licensed(&kieu, &"Trăm năm trong cõi người ta,\n".repeat(4_000))?;
  licensed(&data.join("scratch.tmp"), "half written")?;
  fs::write(data.join(".kimquyignore"), "*.tmp\n")?;
  fs::write(data.join("unlicensed.txt"), "no license yet")?;
  let publisher = Node::start(store.path(), config(&data, catalog, "")?).await?;

  let first = publisher.upkeep().await?;
  let folder = report(&first.folders)?;
  assert_eq!(folder.published.first, ["poems/kieu.txt"]);
  assert_eq!(folder.pending.first, ["unlicensed.txt"]);
  let view = common::view(publisher.catalogs(), &catalog)?;
  let record = view
    .iter()
    .map(|(_, v)| v.entry.clone())
    .find(|r| r.path == "poems/kieu.txt")
    .ok_or("kieu.txt is not listed")?;
  assert_eq!(record.license, License::Spdx("CC0-1.0".into()));
  assert_eq!(record.title, "Truyện Kiều");
  assert_eq!(
    view.iter().count(),
    1,
    "ignored and unlicensed files stay out"
  );
  assert!(
    !store.path().join("files/poems/kieu.txt").exists(),
    "the node serves the file from the folder without a copy"
  );

  // Another node reads the file from the publisher, which serves it from the folder.
  let reader_folder = tempfile::tempdir()?;
  let reader = Node::start(
    reader_folder.path(),
    NodeConfig::parse(&format!(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\nseeds = [\"{}\"]\n\n[catalog.\"{catalog}\"]\nstorage.quota = 0\n",
      publisher.network().invite()?
    ))?,
  )
  .await?;
  reader.upkeep().await?;
  let out = work.path().join("read.txt");
  reader.read(record.content_id, &out).await?;
  assert_eq!(fs::read(&out)?, fs::read(&kieu)?);

  // An edit is published as a new version that names the old one, which
  // stays in the catalog.
  let second = publisher.upkeep().await?;
  assert_eq!(report(&second.folders)?.unchanged, 1);
  fs::write(&kieu, "Chữ tâm kia mới bằng ba chữ tài.\n".repeat(4_000))?;
  publisher.upkeep().await?;
  let view = common::view(publisher.catalogs(), &catalog)?;
  let edited = view
    .iter()
    .map(|(_, v)| v.entry.clone())
    .find(|r| r.path == "poems/kieu.txt" && r.content_id != record.content_id)
    .ok_or("the edit is not listed")?;
  assert_eq!(edited.replaces, Some(record.content_id));
  assert!(view.get(&record.content_id.0).is_some());

  // A file removed with unpublish stays in the folder and is not published again.
  publisher.publisher().unpublish_file(
    catalog,
    edited.content_id,
    RemovalReason::Copyright,
    None,
  )?;
  let after = publisher.upkeep().await?;
  assert!(kieu.exists(), "the node never deletes a file in the folder");
  assert_eq!(report(&after.folders)?.skipped.total, 1);
  let view = common::view(publisher.catalogs(), &catalog)?;
  assert!(view.get(&edited.content_id.0).is_none());

  reader.shutdown().await?;
  publisher.shutdown().await?;
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn healing_and_torrent_settings_follow_the_folder_and_the_sidecar() -> TestResult {
  let work = tempfile::tempdir()?;
  let data = work.path().join("data");
  fs::create_dir_all(&data)?;
  let store = tempfile::tempdir()?;
  let catalog = {
    let node = Node::start(
      store.path(),
      NodeConfig::parse("[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n")?,
    )
    .await?;
    let catalog = node.publisher().create_catalog(
      "Thơ",
      "takedown@example.org",
      PublisherParams::default(),
      &work.path().join("recovery.key"),
    )?;
    node.shutdown().await?;
    catalog
  };
  for name in ["bad.txt", "folder.txt", "own.txt"] {
    fs::write(data.join(name), format!("{name}\n").repeat(100))?;
  }
  // A group of 40 shards with 10 data shards cannot heal at 10.
  fs::write(data.join("bad.txt.kimquy.toml"), "healing.threshold = 10\n")?;
  fs::write(
    data.join("own.txt.kimquy.toml"),
    "coding = { data = 2, parity = 2 }\nhealing.threshold = 3\nbittorrent.create_torrent = true\n",
  )?;
  fs::write(
    data.join("folder.txt.kimquy.toml"),
    "coding.block_size = \"8 MiB\"\n",
  )?;
  let config = NodeConfig::parse(&format!(
    "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n\n[[folder]]\npath = \"{}\"\ncatalog = \"{catalog}\"\ndefault_license = \"CC0-1.0\"\nhealing.threshold = 30\nbittorrent.create_torrent = false\n",
    data.display()
  ))?;
  let publisher = Node::start(store.path(), config).await?;
  // The healing threshold of a file's record, and whether it lists a torrent.
  let listed = |name: &str| -> Result<(Option<u16>, bool), Box<dyn Error>> {
    let view = common::view(publisher.catalogs(), &catalog)?;
    let record = view
      .iter()
      .map(|(_, v)| v.entry.clone())
      .find(|r| r.path == name)
      .ok_or_else(|| format!("{name} is not listed"))?;
    Ok((
      record.replication.healing_threshold,
      record.sources.iter().any(|s| s.scheme == "btih"),
    ))
  };

  let first = publisher.upkeep().await?;
  let folder = report(&first.folders)?;
  assert_eq!(folder.published.first, ["folder.txt", "own.txt"]);
  assert_eq!(folder.skipped.total, 1, "{:?}", folder.skipped);
  assert_eq!(listed("folder.txt")?, (Some(30), false));
  let block_size = |name: &str| -> Result<usize, Box<dyn Error>> {
    let content = kimquy_content::ContentId::of_file(&data.join(name))?;
    let layout = publisher.store().layout(content)?.ok_or("no layout")?;
    Ok(layout.block_size().bytes() >> 20)
  };
  assert_eq!((block_size("folder.txt")?, block_size("own.txt")?), (8, 1));
  assert_eq!(listed("own.txt")?, (Some(3), true));

  // Settings that change reach the record, though the content stays the same;
  // the file keeps the coding it was published with.
  fs::write(data.join("own.txt.kimquy.toml"), "healing.threshold = 4\n")?;
  let second = publisher.upkeep().await?;
  assert_eq!(report(&second.folders)?.published.first, ["own.txt"]);
  assert_eq!(listed("own.txt")?, (Some(4), false));
  let third = publisher.upkeep().await?;
  assert_eq!(report(&third.folders)?.unchanged, 2);

  publisher.shutdown().await?;
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_node_publishes_a_new_file_without_waiting_for_its_next_round() -> TestResult {
  let work = tempfile::tempdir()?;
  let data = work.path().join("data");
  fs::create_dir_all(&data)?;
  let store = tempfile::tempdir()?;
  let catalog = {
    let node = Node::start(
      store.path(),
      NodeConfig::parse("[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n")?,
    )
    .await?;
    let catalog = node.publisher().create_catalog(
      "Thơ",
      "takedown@example.org",
      PublisherParams::default(),
      &work.path().join("recovery.key"),
    )?;
    node.shutdown().await?;
    catalog
  };
  let node = Node::start(store.path(), config(&data, catalog, "")?).await?;
  let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
  let (published, mut rounds) = tokio::sync::mpsc::unbounded_channel();
  let running = tokio::spawn(node.run_until(
    Duration::from_secs(3600),
    async move {
      let _ = stopped.await;
    },
    move |upkeep| {
      let names = upkeep
        .folders
        .iter()
        .flat_map(|f| f.published.first.clone());
      let _ = published.send(names.collect::<Vec<_>>());
    },
  ));
  assert_eq!(rounds.recv().await, Some(vec![]));
  licensed(&data.join("kieu.txt"), "Trăm năm trong cõi người ta\n")?;
  let found = tokio::time::timeout(Duration::from_secs(60), async {
    while let Some(names) = rounds.recv().await {
      if names == ["kieu.txt"] {
        return true;
      }
    }
    false
  })
  .await?;
  assert!(found);
  let _ = stop.send(());
  running.await??;
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_scan_publishes_many_files_in_one_version_of_the_catalog() -> TestResult {
  let work = tempfile::tempdir()?;
  let data = work.path().join("data");
  fs::create_dir_all(&data)?;
  let store = tempfile::tempdir()?;
  // The catalog exists before the folder names it.
  let setup = NodeConfig::parse("[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n")?;
  let node = Node::start(store.path(), setup).await?;
  let catalog = node.publisher().create_catalog(
    "Thơ",
    "takedown@example.org",
    PublisherParams {
      coding: Some(CodingParams::new(2, 2)?),
      ..PublisherParams::default()
    },
    &work.path().join("recovery.key"),
  )?;
  node.shutdown().await?;

  for n in 0..40 {
    licensed(&data.join(format!("{n:02}.txt")), &format!("Câu {n}\n"))?;
  }
  licensed(&data.join("copy.txt"), "Câu 7\n")?;
  let node = Node::start(store.path(), config(&data, catalog, "")?).await?;
  let first = node.upkeep().await?;
  let folder = report(&first.folders)?;
  assert_eq!((folder.published.total, folder.skipped.total), (40, 1));
  let view = common::view(node.catalogs(), &catalog)?;
  assert_eq!(view.iter().count(), 40);
  for (_, visible) in view.iter() {
    let content = visible.entry.content_id;
    let file = data.join(&visible.entry.path);
    assert_eq!(content, kimquy_content::ContentId::of_file(&file)?);
    assert!(node.store().whole_file_path(content)?.is_some());
  }
  let versions = |node: &Node| -> Result<u64, Box<dyn Error>> {
    let head = node.catalogs().head(&catalog)?.ok_or("no head")?;
    Ok(head.verify()?.1[0].seq)
  };
  let signed = versions(&node)?;
  assert!(signed <= 2, "{signed} versions for one scan");

  // A scan that finds nothing to publish signs nothing.
  let again = node.upkeep().await?;
  assert_eq!(report(&again.folders)?.unchanged, 40);
  assert_eq!(versions(&node)?, signed);
  node.shutdown().await?;
  Ok(())
}

/// A catalog in a new store at `store`, and its CatalogID.
async fn catalog_in(store: &Path, recovery: &Path) -> Result<CatalogId, Box<dyn Error>> {
  let config = "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n";
  let node = Node::start(store, NodeConfig::parse(config)?).await?;
  let catalog = node.publisher().create_catalog(
    "Thơ",
    "takedown@example.org",
    PublisherParams::default(),
    recovery,
  )?;
  node.shutdown().await?;
  Ok(catalog)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_mount_point_retires_nothing_and_one_bad_file_stops_nothing() -> TestResult {
  let work = tempfile::tempdir()?;
  let data = work.path().join("data");
  fs::create_dir(&data)?;
  let store = tempfile::tempdir()?;
  let catalog = catalog_in(store.path(), &work.path().join("recovery.key")).await?;
  let text = format!(
    "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n\n[[folder]]\npath = \"{}\"\ncatalog = \"{catalog}\"\non_change = \"unpublish\"\non_delete = \"unpublish\"\n",
    data.display()
  );
  // The first in order says that it is in the public domain and not why.
  fs::write(data.join("a.txt"), "a")?;
  fs::write(
    data.join("a.txt.kimquy.toml"),
    "license = \"public-domain\"\n",
  )?;
  licensed(&data.join("b.txt"), "b")?;
  let node = Node::start(store.path(), NodeConfig::parse(&text)?).await?;
  let round = node.upkeep().await?;
  let first = report(&round.folders)?;
  assert_eq!(first.published.first, ["b.txt"]);
  assert_eq!(first.skipped.total, 1, "{:?}", first.skipped);
  let listed = || -> Result<Vec<String>, Box<dyn Error>> {
    let view = common::view(node.catalogs(), &catalog)?;
    let mut paths: Vec<_> = view.iter().map(|(_, v)| v.entry.path.clone()).collect();
    paths.sort();
    Ok(paths)
  };

  // The drive is away, and its mount point is an empty folder.
  let away = work.path().join("away");
  fs::rename(&data, &away)?;
  fs::create_dir(&data)?;
  let round = node.upkeep().await?;
  let empty = round.folders.first().ok_or("no report")?;
  assert!(empty.error.is_some() && empty.left.total == 0);
  assert_eq!(listed()?, ["b.txt"]);
  fs::remove_dir(&data)?;
  fs::rename(&away, &data)?;
  node.upkeep().await?;

  // The content of a changed file lives on under another name.
  licensed(&data.join("c.txt"), "b")?;
  licensed(&data.join("b.txt"), "b, second edition")?;
  node.upkeep().await?;
  assert_eq!(listed()?, ["b.txt", "c.txt"]);
  let old = kimquy_content::ContentId::of_reader(&b"b"[..])?;
  assert!(node.store().whole_file_path(old)?.is_some());
  node.shutdown().await?;
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_in_the_store_folder_is_ever_published() -> TestResult {
  let work = tempfile::tempdir()?;
  let store = tempfile::tempdir()?;
  let catalog = catalog_in(store.path(), &work.path().join("recovery.key")).await?;
  for folder in [store.path().to_path_buf(), store.path().join("keys")] {
    let text = format!(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n\n[[folder]]\npath = \"{}\"\ncatalog = \"{catalog}\"\ndefault_license = \"CC0-1.0\"\n",
      folder.display()
    );
    let node = Node::start(store.path(), NodeConfig::parse(&text)?).await?;
    let round = node.upkeep().await?;
    let refused = round.folders.first().ok_or("no report")?;
    assert!(
      refused
        .error
        .as_ref()
        .is_some_and(|e| e.contains("secret keys"))
    );
    assert_eq!(common::view(node.catalogs(), &catalog)?.len(), 0);
    node.shutdown().await?;
  }
  Ok(())
}
