//! A node that pins a catalog keeps each file whole as an ordinary file in
//! its store, within the catalog's quota.

use std::error::Error;
use std::fs;
use std::path::Path;

use kimquy_catalog::{CatalogId, License, PublisherParams};
use kimquy_erasure::CodingParams;
use kimquy_node::{FileInfo, Node, NodeConfig, SEARCH_FOLDER, Upkeep};
use kimquy_search::{Search, SearchIndex};

type TestResult = Result<(), Box<dyn Error>>;

fn pinned(upkeep: &Upkeep, catalog: CatalogId) -> (usize, usize) {
  upkeep
    .replicated
    .iter()
    .filter(|(id, _)| *id == catalog)
    .map(|(_, r)| (r.pinned, r.over_quota))
    .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pinned_catalog_is_kept_as_whole_files() -> TestResult {
  let work = tempfile::tempdir()?;
  let text = "Ăn quả nhớ kẻ trồng cây.\n".repeat(30_000).into_bytes();
  let path = work.path().join("tuc-ngu.txt");
  fs::write(&path, &text)?;
  let publisher_folder = tempfile::tempdir()?;
  let publisher = Node::start(
    publisher_folder.path(),
    NodeConfig::parse(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n\n[storage]\nquota = \"1 GiB\"\n",
    )?,
  )
  .await?;
  let catalog = publisher.publisher().create_catalog(
    "Tục ngữ",
    "takedown@example.org",
    PublisherParams {
      coding: Some(CodingParams::new(2, 2)?),
      ..PublisherParams::default()
    },
    &work.path().join("recovery.key"),
  )?;
  publisher.publisher().publish_file(
    catalog,
    &path,
    FileInfo {
      path: "texts/tuc-ngu.txt".into(),
      title: "Tục ngữ".into(),
      media_type: None,
      license: License::Spdx("CC0-1.0".into()),
      attribution: None,
      sources: vec![],
    },
  )?;
  publisher.upkeep().await?;
  let invite = publisher.network().invite()?;
  let pinning = |quota: &str| {
    NodeConfig::parse(&format!(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\nseeds = [\"{invite}\"]\n\n[catalog.\"{catalog}\"]\nstorage.quota = \"{quota}\"\nstorage.pin = \"full\"\nsearch.index_content = true\n"
    ))
  };

  let folder = tempfile::tempdir()?;
  let node = Node::start(folder.path(), pinning("1 GiB")?).await?;
  assert_eq!(pinned(&node.upkeep().await?, catalog), (1, 0));
  assert_eq!(
    fs::read(folder.path().join("files/texts/tuc-ngu.txt"))?,
    text
  );
  // The words of its text are in the search index, and only those of files kept whole.
  let found = |store: &Path| -> Result<usize, Box<dyn Error>> {
    let index = SearchIndex::open_read_only(&store.join(SEARCH_FOLDER))?;
    let words = Search {
      text: "trồng cây".into(),
      ..Search::default()
    };
    Ok(index.search(&words)?.len())
  };
  assert_eq!(found(folder.path())?, 1);
  // Pinned once, the file stays and is not fetched again.
  assert_eq!(pinned(&node.upkeep().await?, catalog), (0, 0));

  let small = tempfile::tempdir()?;
  let short = Node::start(small.path(), pinning("1 KiB")?).await?;
  assert_eq!(pinned(&short.upkeep().await?, catalog), (0, 1));
  assert!(!small.path().join("files/texts/tuc-ngu.txt").exists());
  assert_eq!(found(small.path())?, 0);

  short.shutdown().await?;
  node.shutdown().await?;
  publisher.shutdown().await?;
  Ok(())
}
