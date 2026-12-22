//! A locked catalog: files its publisher adds wait for the operator of a node
//! that follows it, and files its publisher removes go at once.

use std::error::Error;
use std::fs;
use std::path::Path;

use kimquy_catalog::{CatalogId, License, PublisherParams, RemovalReason};
use kimquy_content::ContentId;
use kimquy_erasure::CodingParams;
use kimquy_node::{FileInfo, Node, NodeConfig, NodeError, Placing, Reply, Request, Waiting};

type TestResult = Result<(), Box<dyn Error>>;

fn config(extra: &str) -> Result<NodeConfig, NodeError> {
  NodeConfig::parse(&format!(
    "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n{extra}"
  ))
}

fn info(name: &str) -> FileInfo {
  FileInfo {
    path: name.into(),
    title: name.into(),
    media_type: None,
    license: License::Spdx("CC0-1.0".into()),
    attribution: None,
    sources: vec![],
  }
}

fn publish(
  node: &Node,
  catalog: CatalogId,
  work: &Path,
  name: &str,
) -> Result<ContentId, Box<dyn Error>> {
  let file = work.join(name);
  fs::write(&file, format!("{name}\n").repeat(500))?;
  Ok(node.publisher().publish_file(catalog, &file, info(name))?)
}

fn review(node: &Node, catalog: CatalogId) -> Result<Waiting, Box<dyn Error>> {
  match node.commands().apply(Request::Review { catalog })? {
    Reply::Waiting(waiting) => Ok(waiting),
    other => Err(format!("{other:?}").into()),
  }
}

fn approve(
  node: &Node,
  catalog: CatalogId,
  version: Option<[u8; 32]>,
  files: Vec<ContentId>,
) -> Result<Reply, NodeError> {
  node.commands().apply(Request::Approve {
    catalog,
    version,
    files,
  })
}

fn holds(node: &Node, content: ContentId) -> Result<bool, Box<dyn Error>> {
  Ok(!node.store().shards_of(content)?.is_empty())
}

#[tokio::test(flavor = "multi_thread")]
async fn files_added_after_the_lock_wait_and_removals_do_not() -> TestResult {
  let work = tempfile::tempdir()?;
  let stores = [tempfile::tempdir()?, tempfile::tempdir()?];
  let publisher = Node::start(stores[0].path(), config("")?).await?;
  let catalog = publisher.publisher().create_catalog(
    "Thư viện",
    "takedown@example.org",
    PublisherParams {
      coding: Some(CodingParams::new(1, 1)?),
      ..PublisherParams::default()
    },
    &work.path().join("recovery.key"),
  )?;
  let one = publish(&publisher, catalog, work.path(), "one.txt")?;
  publisher.upkeep().await?;
  let follows = |more: &str| -> Result<NodeConfig, Box<dyn Error>> {
    Ok(config(&format!(
      "seeds = [\"{}\"]\n\n[catalog.\"{catalog}\"]\nstorage.quota = \"1 GiB\"\n{more}",
      publisher.network().invite()?
    ))?)
  };
  let follower = Node::start(stores[1].path(), follows("")?).await?;
  follower.upkeep().await?;
  follower.upkeep().await?;
  assert!(holds(&follower, one)?);
  assert_eq!(review(&follower, catalog)?.total, 0);

  let two = publish(&publisher, catalog, work.path(), "two.txt")?;
  publisher.upkeep().await?;
  assert_eq!(follower.upkeep().await?.waiting, [(catalog, 1)]);
  assert!(follower.upkeep().await?.waiting.is_empty(), "told once");
  assert!(!holds(&follower, two)?);
  let out = work.path().join("copy.txt");
  assert!(matches!(
    follower.read(two, &out).await,
    Err(NodeError::Refused(_))
  ));
  let looked_at = review(&follower, catalog)?;
  assert_eq!((looked_at.total, looked_at.files[0].content), (1, two));

  // A file added after the operator looked is not approved with the others.
  let three = publish(&publisher, catalog, work.path(), "three.txt")?;
  publisher
    .publisher()
    .unpublish_file(catalog, one, RemovalReason::Legal, None)?;
  publisher.upkeep().await?;
  follower.upkeep().await?;
  assert!(!holds(&follower, one)?, "a removal needs no approval");
  assert!(approve(&follower, catalog, Some(looked_at.version), vec![]).is_err());
  assert!(approve(&follower, catalog, None, vec![one]).is_err());
  assert_eq!(
    approve(&follower, catalog, None, vec![two])?,
    Reply::Approved(1)
  );
  follower.upkeep().await?;
  assert!(holds(&follower, two)?);
  assert!(!holds(&follower, three)?);
  follower.read(two, &out).await?;
  assert_eq!(fs::read(&out)?, fs::read(work.path().join("two.txt"))?);

  let looked_at = review(&follower, catalog)?;
  assert_eq!((looked_at.total, looked_at.files[0].content), (1, three));
  approve(&follower, catalog, Some(looked_at.version), vec![])?;
  follower.upkeep().await?;
  assert!(holds(&follower, three)?);

  // A new version waits as any file does, and names the one it replaces, also
  // when that one is gone.
  let edited = work.path().join("three.txt");
  fs::write(&edited, "another text")?;
  let placing = Placing {
    replaces: Some(three),
    unpublish_replaced: true,
    ..Placing::default()
  };
  let info = info("three.txt");
  let newer = publisher
    .publisher()
    .publish(catalog, &edited, info, &placing)?;
  publisher.upkeep().await?;
  follower.upkeep().await?;
  let files = review(&follower, catalog)?.files;
  assert_eq!((files.len(), files[0].content), (1, newer));
  assert_eq!(files[0].replaces.as_deref(), Some("three.txt"));
  assert!(!holds(&follower, three)?);

  // An unlocked catalog takes what comes, and a lock starts from there.
  follower.shutdown().await?;
  let follower = Node::start(stores[1].path(), follows("updates.lock = false\n")?).await?;
  let four = publish(&publisher, catalog, work.path(), "four.txt")?;
  publisher.upkeep().await?;
  follower.upkeep().await?;
  assert!(holds(&follower, four)?);
  follower.shutdown().await?;
  let follower = Node::start(stores[1].path(), follows("")?).await?;
  assert_eq!(review(&follower, catalog)?.total, 0);
  for node in [publisher, follower] {
    node.shutdown().await?;
  }
  Ok(())
}
