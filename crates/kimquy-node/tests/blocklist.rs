//! A node neither holds nor reads a file on its local blocklist or on a
//! blocklist feed it follows, while a node without them holds it.

mod common;

use std::error::Error;
use std::fs;

use common::key;
use kimquy_catalog::{
  BlockEntry, Branch, CatalogHead, CatalogId, CatalogKind, Genesis, Header, HeaderChain, License,
  PublicKey, PublisherParams, RemovalReason, Signer,
};
use kimquy_content::ContentId;
use kimquy_erasure::CodingParams;
use kimquy_node::{Catalogs, FileInfo, Node, NodeConfig, NodeError, Upkeep};

type TestResult = Result<(), Box<dyn Error>>;

/// Commits a blocklist feed that blocks `content` into `catalogs`.
fn feed(catalogs: &Catalogs, content: ContentId) -> Result<CatalogId, Box<dyn Error>> {
  let owner = key("feed-owner");
  let genesis = Genesis {
    owner: PublicKey::of(&owner),
    recovery_key_hash: PublicKey::of(&key("feed-recovery")).hash(),
  };
  let id = genesis.id()?;
  let mut header = Header::new(id, 1, 1_800_000_001, "Blocked here", "legal@example.org");
  header.kind = CatalogKind::Blocklist;
  header.signers = vec![Signer {
    key: PublicKey::of(&owner),
    label: "main".into(),
  }];
  let header = header.sign(&owner)?;
  let mut branch = Branch::<BlockEntry>::new();
  branch.add(BlockEntry {
    content_id: content,
    reason: RemovalReason::Legal,
    note: None,
    license: License::Spdx("CC0-1.0".into()),
    time: 1_800_000_001,
    extensions: vec![],
  })?;
  let root = branch.commit(&mut catalogs.nodes(), &owner, id, 1, 1_800_000_001)?;
  let verified = HeaderChain {
    genesis: genesis.clone(),
    headers: vec![header],
    resets: vec![],
  }
  .verify()?;
  catalogs.merge_head(&CatalogHead::new(&verified, genesis, [&root]))?;
  Ok(id)
}

fn fetched(upkeep: &Upkeep, catalog: CatalogId) -> usize {
  upkeep
    .replicated
    .iter()
    .filter(|(id, _)| *id == catalog)
    .map(|(_, r)| r.fetched + r.rebuilt)
    .sum()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blocked_file_is_neither_held_nor_read() -> TestResult {
  let work = tempfile::tempdir()?;
  let path = work.path().join("ca-dao.txt");
  fs::write(&path, "Bầu ơi thương lấy bí cùng.\n".repeat(20_000))?;
  let publisher_folder = tempfile::tempdir()?;
  let publisher = Node::start(
    publisher_folder.path(),
    NodeConfig::parse(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n\n[storage]\nquota = \"1 GiB\"\n",
    )?,
  )
  .await?;
  let catalog = publisher.publisher().create_catalog(
    "Ca dao",
    "takedown@example.org",
    PublisherParams {
      coding: Some(CodingParams::new(2, 2)?),
      ..PublisherParams::default()
    },
    &work.path().join("recovery.key"),
  )?;
  let content = publisher.publisher().publish_file(
    catalog,
    &path,
    FileInfo {
      path: "ca-dao.txt".into(),
      title: "Ca dao".into(),
      media_type: None,
      license: License::Spdx("CC0-1.0".into()),
      attribution: None,
      sources: vec![],
    },
  )?;
  publisher.upkeep().await?;
  let invite = publisher.network().invite()?;
  let holder_config = |extra: &str| {
    NodeConfig::parse(&format!(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\nseeds = [\"{invite}\"]\n\n[blocklist]\n{extra}\n\n[catalog.\"{catalog}\"]\nstorage.quota = \"1 GiB\"\n"
    ))
  };

  // A holder without a blocklist takes its shards.
  let plain_folder = tempfile::tempdir()?;
  let plain = Node::start(plain_folder.path(), holder_config("")?).await?;
  assert!(fetched(&plain.upkeep().await?, catalog) > 0);

  // One that blocks the file locally takes none and will not read it.
  let local_folder = tempfile::tempdir()?;
  let local = Node::start(
    local_folder.path(),
    holder_config(&format!("local = [\"{content}\"]"))?,
  )
  .await?;
  assert_eq!(fetched(&local.upkeep().await?, catalog), 0);
  assert!(
    local
      .read(content, &work.path().join("local.txt"))
      .await
      .is_err()
  );
  // It does not publish the file either, which it would refuse to serve.
  let own = local.publisher().create_catalog(
    "Của tôi",
    "takedown@example.org",
    PublisherParams::default(),
    &work.path().join("own-recovery.key"),
  )?;
  let refused = local.publisher().publish_file(
    own,
    &path,
    FileInfo {
      path: "ca-dao.txt".into(),
      title: "Ca dao".into(),
      media_type: None,
      license: License::Spdx("CC0-1.0".into()),
      attribution: None,
      sources: vec![],
    },
  );
  assert!(matches!(refused, Err(NodeError::Refused(_))), "{refused:?}");

  // One that follows a feed listing the file does the same.
  let feed_folder = tempfile::tempdir()?;
  let feed_id = feed(&Catalogs::open(feed_folder.path())?, content)?;
  let followed = Node::start(
    feed_folder.path(),
    holder_config(&format!("feeds = [\"{feed_id}\"]"))?,
  )
  .await?;
  let upkeep = followed.upkeep().await?;
  assert_eq!(fetched(&upkeep, catalog), 0);
  assert!(
    upkeep.replicated.iter().all(|(id, _)| *id != feed_id)
      && upkeep.failed.iter().all(|(id, _)| *id != feed_id),
    "a followed feed is no catalog the node publishes"
  );
  assert!(
    followed
      .read(content, &work.path().join("feed.txt"))
      .await
      .is_err()
  );
  assert!(
    NodeConfig::parse("[blocklist]\nlocal = [\"not-a-content-id\"]\n").is_err(),
    "a malformed entry is refused when the configuration loads"
  );

  followed.shutdown().await?;
  local.shutdown().await?;
  plain.shutdown().await?;
  publisher.shutdown().await?;
  Ok(())
}
