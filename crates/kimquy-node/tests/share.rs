//! A node that only reads shares the files it read: others find it and read
//! from it, until the catalog removes a file.

use std::error::Error;
use std::fs;
use std::path::Path;
use std::time::Duration;

use kimquy_catalog::{CatalogId, License, PublisherParams, RemovalReason};
use kimquy_content::ContentId;
use kimquy_erasure::CodingParams;
use kimquy_node::{FileInfo, HolderStanding, Node, NodeConfig};

const PATIENCE: Duration = Duration::from_secs(5);

type TestResult = Result<(), Box<dyn Error>>;

async fn reader(
  folder: &Path,
  seed: &Node,
  catalog: CatalogId,
  options: &str,
) -> Result<Node, Box<dyn Error>> {
  let config = format!(
    "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\ndht_per_range = 20\nseeds = [\"{}\"]\n\n[catalog.\"{catalog}\"]\nstorage.quota = 0\n{options}",
    seed.network().invite()?
  );
  let node = Node::start(folder, NodeConfig::parse(&config)?).await?;
  node.upkeep().await?;
  Ok(node)
}

fn publish(
  node: &Node,
  catalog: CatalogId,
  work: &Path,
  name: &str,
  text: &str,
) -> Result<ContentId, Box<dyn Error>> {
  let path = work.join(name);
  fs::write(&path, text)?;
  Ok(node.publisher().publish_file(
    catalog,
    &path,
    FileInfo {
      path: name.into(),
      title: name.into(),
      media_type: None,
      license: License::Spdx("CC0-1.0".into()),
      attribution: None,
      sources: vec![],
    },
  )?)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reader_shares_what_it_read_until_the_catalog_removes_it() -> TestResult {
  let work = tempfile::tempdir()?;
  let folders = [
    tempfile::tempdir()?,
    tempfile::tempdir()?,
    tempfile::tempdir()?,
    tempfile::tempdir()?,
  ];
  let publisher = Node::start(
    folders[0].path(),
    // A publisher is found and read from without giving any quota.
    NodeConfig::parse(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\ndht_per_range = 20\n",
    )?,
  )
  .await?;
  let catalog = publisher.publisher().create_catalog(
    "Tục ngữ",
    "takedown@example.org",
    PublisherParams {
      coding: Some(CodingParams::new(4, 4)?),
      ..PublisherParams::default()
    },
    &work.path().join("recovery.key"),
  )?;
  let text = "Một cây làm chẳng nên non.\n".repeat(30_000);
  let kept = publish(&publisher, catalog, work.path(), "kept.txt", &text)?;
  let removed = publish(&publisher, catalog, work.path(), "removed.txt", "Gió.\n")?;
  publisher.upkeep().await?;

  let first = reader(folders[1].path(), &publisher, catalog, "").await?;
  let private = "sharing.reads = false\n";
  let silent = reader(folders[2].path(), &publisher, catalog, private).await?;
  for content in [kept, removed] {
    let out = work.path().join(content.to_string());
    first.read(content, &out).await?;
    fs::remove_file(&out)?;
    silent.read(content, &out).await?;
  }
  first.upkeep().await?;
  silent.upkeep().await?;

  let second = reader(folders[3].path(), &publisher, catalog, "").await?;
  let peer = second.network().connect(first.network().addr()).await?;
  assert_eq!(peer.held(&removed.0, PATIENCE).await?.len(), 4);
  let closed = second.network().connect(silent.network().addr()).await?;
  assert!(closed.held(&kept.0, PATIENCE).await?.is_empty());

  // The reader is asked for shards, and counts toward no durability.
  let status = publisher.status(catalog).await?;
  let others: Vec<_> = status.holders.iter().skip(1).collect();
  assert_eq!(others.len(), 1, "{others:?}");
  assert_eq!(others[0].public_key, first.network().public_key());
  assert_eq!(
    (others[0].capacity, others[0].standing),
    (0, HolderStanding::Unproven)
  );

  publisher
    .publisher()
    .unpublish_file(catalog, removed, RemovalReason::Error, None)?;
  publisher.upkeep().await?;
  first.upkeep().await?;
  assert!(peer.held(&removed.0, PATIENCE).await?.is_empty());

  // With the publisher gone, the first reader is the only one with the file.
  publisher.shutdown().await?;
  silent.shutdown().await?;
  let out = work.path().join("copy.txt");
  let report = second.read(kept, &out).await?;
  assert_eq!((report.from_holders, report.from_sources), (4, 0));
  assert_eq!(fs::read_to_string(&out)?, text);

  // What it read stays after a restart, and goes when the operator gives
  // sharing no space.
  first.shutdown().await?;
  let again = reader(folders[1].path(), &second, catalog, "").await?;
  let peer = second.network().connect(again.network().addr()).await?;
  assert_eq!(peer.held(&kept.0, PATIENCE).await?.len(), 4);
  again.shutdown().await?;
  let options = "\n[sharing]\ncache = 0\n";
  let emptied = reader(folders[1].path(), &second, catalog, options).await?;
  let peer = second.network().connect(emptied.network().addr()).await?;
  assert!(peer.held(&kept.0, PATIENCE).await?.is_empty());
  emptied.shutdown().await?;
  second.shutdown().await?;
  Ok(())
}
