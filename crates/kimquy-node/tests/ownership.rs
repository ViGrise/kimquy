//! A catalog that gets a new owner key, by a handoff or by its recovery key,
//! keeps what it lists, and its followers accept the new key alone.

use std::error::Error;
use std::fs;
use std::path::Path;

use kimquy_catalog::{CatalogId, License, Record, SECRET_KEY_LEN};
use kimquy_content::ContentId;
use kimquy_node::{FileInfo, Node, NodeConfig, NodeError};

type TestResult = Result<(), Box<dyn Error>>;

async fn node(folder: &Path, extra: &str) -> Result<Node, Box<dyn Error>> {
  let config = format!("[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n{extra}");
  Ok(Node::start(folder, NodeConfig::parse(&config)?).await?)
}

fn publish(node: &Node, catalog: CatalogId, file: &Path) -> Result<ContentId, NodeError> {
  let name = file.file_name().unwrap_or_default().to_string_lossy();
  node.publisher().publish_file(
    catalog,
    file,
    FileInfo {
      path: name.clone().into_owned(),
      title: name.into_owned(),
      media_type: None,
      license: License::Spdx("CC0-1.0".into()),
      attribution: None,
      sources: vec![],
    },
  )
}

/// How many files `node` sees in `catalog`, and the number of recovery resets.
fn seen(node: &Node, catalog: CatalogId) -> Result<(usize, u64), Box<dyn Error>> {
  let (verified, view) = node.catalogs().view::<Record>(&catalog)?.ok_or("no head")?;
  Ok((view.len(), verified.epoch))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_catalog_changes_its_owner_key_and_is_taken_back_from_a_thief() -> TestResult {
  let work = tempfile::tempdir()?;
  let file = |name: &str| -> Result<std::path::PathBuf, Box<dyn Error>> {
    let path = work.path().join(name);
    fs::write(&path, format!("{name}\n").repeat(500))?;
    Ok(path)
  };
  let store = tempfile::tempdir()?;
  let publisher = node(store.path(), "").await?;
  let recovery = work.path().join("recovery.key");
  let catalog = publisher.publisher().create_catalog(
    "Sử thi",
    "takedown@example.org",
    Default::default(),
    &recovery,
  )?;
  publish(&publisher, catalog, &file("one.txt")?)?;
  let key_file = store
    .path()
    .join("keys")
    .join(catalog.to_string())
    .join("owner.key");
  let first_key = fs::read(&key_file)?;

  publisher.publisher().rotate_owner(catalog)?;
  let second_key = fs::read(&key_file)?;
  assert_ne!(first_key, second_key);
  publish(&publisher, catalog, &file("two.txt")?)?;
  assert_eq!(seen(&publisher, catalog)?, (2, 0));

  // A follower takes the new owner key over the network.
  publisher.upkeep().await?;
  let follower_store = tempfile::tempdir()?;
  let follower = node(
    follower_store.path(),
    &format!(
      "seeds = [\"{}\"]\n\n[catalog.\"{catalog}\"]\nstorage.quota = 0\n",
      publisher.network().invite()?
    ),
  )
  .await?;
  follower.upkeep().await?;
  assert_eq!(seen(&follower, catalog)?, (2, 0));

  // A thief with a copy of the current key hands the catalog to itself on
  // another store, and the follower hears of it.
  let thief_store = tempfile::tempdir()?;
  let thief = node(
    thief_store.path(),
    &format!("seeds = [\"{}\"]\n", publisher.network().invite()?),
  )
  .await?;
  let head = publisher.catalogs().head(&catalog)?.ok_or("no head")?;
  thief.catalogs().merge_head(&head)?;
  for tree in [head.verify()?.1[0].records, head.verify()?.1[0].tombstones] {
    kimquy_catalog::tree::fetch(
      &tree,
      &mut thief.catalogs().nodes(),
      &publisher.catalogs().nodes(),
    )?;
  }
  let thief_key = thief_store
    .path()
    .join("keys")
    .join(catalog.to_string())
    .join("owner.key");
  fs::create_dir_all(thief_key.parent().ok_or("no folder")?)?;
  fs::write(&thief_key, &second_key)?;
  thief.publisher().rotate_owner(catalog)?;
  publish(&thief, catalog, &file("forged.txt")?)?;
  let stolen = thief.catalogs().head(&catalog)?.ok_or("no head")?;
  follower.catalogs().merge_head(&stolen)?;

  // A key that is not the recovery key changes nothing.
  let next = work.path().join("next-recovery.key");
  let wrong = work.path().join("wrong.key");
  fs::write(&wrong, [7; SECRET_KEY_LEN])?;
  assert!(
    publisher
      .publisher()
      .recover_catalog(catalog, &wrong, &next)
      .is_err()
  );
  assert!(!next.exists());

  publisher
    .publisher()
    .recover_catalog(catalog, &recovery, &next)?;
  assert_eq!(seen(&publisher, catalog)?, (2, 1));
  publish(&publisher, catalog, &file("three.txt")?)?;
  let taken_back = publisher.catalogs().head(&catalog)?.ok_or("no head")?;
  follower.catalogs().merge_head(&taken_back)?;
  let owner = |node: &Node| -> Result<_, Box<dyn Error>> {
    let head = node.catalogs().head(&catalog)?.ok_or("no head")?;
    Ok(head.verify()?.0.owner)
  };
  assert_eq!(owner(&follower)?, owner(&publisher)?);

  // The thief can no longer publish once it hears of the reset, and the spent
  // recovery key takes nothing back.
  thief.catalogs().merge_head(&taken_back)?;
  assert!(matches!(
    publish(&thief, catalog, &file("again.txt")?),
    Err(NodeError::Refused(_))
  ));
  let unused = work.path().join("unused.key");
  assert!(
    publisher
      .publisher()
      .recover_catalog(catalog, &recovery, &unused)
      .is_err()
  );
  publisher
    .publisher()
    .recover_catalog(catalog, &next, &unused)?;
  assert_eq!(seen(&publisher, catalog)?, (3, 2));

  for node in [publisher, follower, thief] {
    node.shutdown().await?;
  }
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_owner_key_left_waiting_by_a_crash_is_put_in_place() -> TestResult {
  let work = tempfile::tempdir()?;
  let store = tempfile::tempdir()?;
  let publisher = node(store.path(), "").await?;
  let catalog = publisher.publisher().create_catalog(
    "Sử thi",
    "takedown@example.org",
    Default::default(),
    &work.path().join("recovery.key"),
  )?;
  let keys = store.path().join("keys").join(catalog.to_string());
  let old = fs::read(keys.join("owner.key"))?;
  publisher.publisher().rotate_owner(catalog)?;
  // As if the node stopped after the catalog named the new key.
  fs::rename(keys.join("owner.key"), keys.join("owner-next.key"))?;
  fs::write(keys.join("owner.key"), old)?;

  let file = work.path().join("one.txt");
  fs::write(&file, "một\n")?;
  publish(&publisher, catalog, &file)?;
  assert_eq!(seen(&publisher, catalog)?, (1, 0));
  assert!(!keys.join("owner-next.key").exists());
  publisher.shutdown().await?;
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_starts_with_a_head_it_cannot_read_and_fetches_it_again() -> TestResult {
  let work = tempfile::tempdir()?;
  let store = tempfile::tempdir()?;
  let publisher = node(store.path(), "").await?;
  let catalog = publisher.publisher().create_catalog(
    "Sử thi",
    "takedown@example.org",
    Default::default(),
    &work.path().join("recovery.key"),
  )?;
  publisher.upkeep().await?;

  let follower_store = tempfile::tempdir()?;
  let heads = follower_store.path().join("catalogs").join("heads");
  fs::create_dir_all(&heads)?;
  fs::write(heads.join(catalog.to_string()), "damaged")?;
  let follower = node(
    follower_store.path(),
    &format!(
      "seeds = [\"{}\"]\n\n[catalog.\"{catalog}\"]\nstorage.quota = 0\n",
      publisher.network().invite()?
    ),
  )
  .await?;
  assert!(seen(&follower, catalog).is_err());
  follower.upkeep().await?;
  assert_eq!(seen(&follower, catalog)?, (0, 0));
  follower.shutdown().await?;
  publisher.shutdown().await?;
  Ok(())
}
