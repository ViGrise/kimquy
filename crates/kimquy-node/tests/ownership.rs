//! A catalog that gets a new owner key keeps what it lists, and its followers
//! accept the new key alone.

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use kimquy_catalog::{CatalogId, KeyId, License, PublisherParams, Record, SECRET_KEY_LEN};
use kimquy_content::ContentId;
use kimquy_node::{
  CatalogEdit, CatalogKeys, FileInfo, Given, KeyRole, NewRecovery, Node, NodeConfig, NodeError,
  RecoveryKey,
};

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

  let second = work.path().join("recovery-2.key");
  publisher
    .publisher()
    .recover_catalog(catalog, &recovery, &second)?;
  let recovery = second;
  let second_key = fs::read(&key_file)?;
  assert_ne!(first_key, second_key);
  publish(&publisher, catalog, &file("two.txt")?)?;
  assert_eq!(seen(&publisher, catalog)?, (2, 1));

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
  assert_eq!(seen(&follower, catalog)?, (2, 1));

  // A thief with a copy of the current key publishes on another store, and
  // the follower hears of it.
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
  assert_eq!(seen(&publisher, catalog)?, (2, 2));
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
  assert_eq!(seen(&publisher, catalog)?, (3, 3));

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
  let recovery = work.path().join("recovery.key");
  let catalog = publisher.publisher().create_catalog(
    "Sử thi",
    "takedown@example.org",
    Default::default(),
    &recovery,
  )?;
  let keys = store.path().join("keys").join(catalog.to_string());
  let old = fs::read(keys.join("owner.key"))?;
  publisher
    .publisher()
    .recover_catalog(catalog, &recovery, &work.path().join("next.key"))?;
  // As if the node stopped after the catalog named the new key.
  fs::rename(keys.join("owner.key"), keys.join("owner-next.key"))?;
  fs::write(keys.join("owner.key"), old)?;

  let file = work.path().join("one.txt");
  fs::write(&file, "một\n")?;
  publish(&publisher, catalog, &file)?;
  assert_eq!(seen(&publisher, catalog)?, (1, 1));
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

fn write(folder: &Path, name: &str) -> Result<PathBuf, Box<dyn Error>> {
  let path = folder.join(name);
  fs::write(&path, format!("{name}\n").repeat(200))?;
  Ok(path)
}

/// A node that follows `catalog` with space, through `seed`.
async fn holder(store: &Path, seed: &Node, catalog: CatalogId) -> Result<Node, Box<dyn Error>> {
  let config = format!(
    "seeds = [\"{}\"]\n\n[catalog.\"{catalog}\"]\nstorage.quota = \"1 GiB\"\n",
    seed.network().invite()?
  );
  node(store, &config).await
}

fn owner_of(node: &Node, catalog: CatalogId) -> Result<KeyId, Box<dyn Error>> {
  let head = node.catalogs().head(&catalog)?.ok_or("no head")?;
  Ok(head.verify()?.0.owner)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_owner_hands_a_catalog_to_another_node() -> TestResult {
  let work = tempfile::tempdir()?;
  let stores = [tempfile::tempdir()?, tempfile::tempdir()?];
  let old = node(stores[0].path(), "").await?;
  let recovery = work.path().join("recovery.key");
  let catalog = old.publisher().create_catalog(
    "Thư viện",
    "old@example.org",
    PublisherParams::default(),
    &recovery,
  )?;
  publish(&old, catalog, &write(work.path(), "one.txt")?)?;
  old.upkeep().await?;
  let new = holder(stores[1].path(), &old, catalog).await?;
  new.upkeep().await?;

  let early = work.path().join("early.request");
  let key = new
    .publisher()
    .request_owner(catalog, &early, &work.path().join("early.key"))?;
  // The catalog changes after the request, so the new owner asks again.
  let edit = |contact: &str| CatalogEdit {
    contact: Some(contact.into()),
    ..CatalogEdit::default()
  };
  old
    .publisher()
    .edit_catalog(catalog, edit("office@example.org"))?;
  assert!(
    old
      .publisher()
      .transfer_owner(catalog, &early, key, &recovery)
      .is_err()
  );
  old.upkeep().await?;
  new.upkeep().await?;
  let request = work.path().join("request");
  let next = work.path().join("next.key");
  assert_eq!(
    new.publisher().request_owner(catalog, &request, &next)?,
    key
  );
  // Asking gives nothing yet, and a request of another key is refused.
  assert!(
    new
      .publisher()
      .edit_catalog(catalog, edit("new@example.org"))
      .is_err()
  );
  assert!(
    old
      .publisher()
      .transfer_owner(catalog, &request, KeyId([7; 32]), &recovery)
      .is_err()
  );
  assert_ne!(owner_of(&old, catalog)?, key);

  // The owner key alone gives nothing away.
  assert!(
    old
      .publisher()
      .transfer_owner(catalog, &request, key, &next)
      .is_err()
  );
  old
    .publisher()
    .transfer_owner(catalog, &request, key, &recovery)?;
  assert!(matches!(
    publish(&old, catalog, &write(work.path(), "late.txt")?),
    Err(NodeError::Refused(_))
  ));
  old.upkeep().await?;
  new.upkeep().await?;
  assert_eq!(owner_of(&new, catalog)?, key);
  // The owner key cannot be revoked, also before it signed a header.
  assert!(new.publisher().revoke_signer(catalog, key, false).is_err());
  new
    .publisher()
    .edit_catalog(catalog, edit("new@example.org"))?;
  let two = publish(&new, catalog, &write(work.path(), "two.txt")?)?;
  assert_eq!(seen(&new, catalog)?, (2, 1));

  // The former owner follows the catalog as any other node.
  let seed = new.network().invite()?;
  old.shutdown().await?;
  new.upkeep().await?;
  let old = node(
    stores[0].path(),
    &format!("seeds = [\"{seed}\"]\n\n[catalog.\"{catalog}\"]\nstorage.quota = \"1 GiB\"\nupdates.lock = false\n"),
  )
  .await?;
  old.upkeep().await?;
  assert_eq!(owner_of(&old, catalog)?, key);
  assert_eq!(seen(&old, catalog)?, (2, 1));
  // The recovery key of the former owner is spent, and the new owner has its own.
  let unused = work.path().join("unused.key");
  assert!(
    old
      .publisher()
      .recover_catalog(catalog, &recovery, &unused)
      .is_err()
  );
  new.publisher().recover_catalog(catalog, &next, &unused)?;
  let copy = work.path().join("copy.txt");
  old.read(two, &copy).await?;
  assert_eq!(fs::read(copy)?, fs::read(work.path().join("two.txt"))?);
  for node in [old, new] {
    node.shutdown().await?;
  }
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn another_node_takes_a_catalog_over_with_its_recovery_key() -> TestResult {
  let work = tempfile::tempdir()?;
  let stores = [tempfile::tempdir()?, tempfile::tempdir()?];
  let old = node(stores[0].path(), "").await?;
  let recovery = work.path().join("recovery.key");
  let catalog = old.publisher().create_catalog(
    "Thư viện",
    "old@example.org",
    PublisherParams::default(),
    &recovery,
  )?;
  publish(&old, catalog, &write(work.path(), "one.txt")?)?;
  old.upkeep().await?;
  let new = holder(stores[1].path(), &old, catalog).await?;
  new.upkeep().await?;

  let next = work.path().join("next.key");
  new.publisher().recover_catalog(catalog, &recovery, &next)?;
  publish(&new, catalog, &write(work.path(), "two.txt")?)?;
  assert_eq!(seen(&new, catalog)?, (2, 1));
  let head = new.catalogs().head(&catalog)?.ok_or("no head")?;
  old.catalogs().merge_head(&head)?;
  assert_eq!(owner_of(&old, catalog)?, owner_of(&new, catalog)?);
  assert!(matches!(
    publish(&old, catalog, &write(work.path(), "late.txt")?),
    Err(NodeError::Refused(_))
  ));
  for node in [old, new] {
    node.shutdown().await?;
  }
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recovery_key_serves_several_catalogs_and_is_never_one_that_signs() -> TestResult {
  let (work, store) = (tempfile::tempdir()?, tempfile::tempdir()?);
  let owner = node(store.path(), "").await?;
  let publisher = owner.publisher();
  let kept = work.path().join("recovery.key");
  let create = |name: &str, recovery: NewRecovery| {
    publisher.create_catalog(name, "takedown@example.org", Default::default(), recovery)
  };
  let first = create("Sử thi", NewRecovery::File(kept.clone()))?;
  let shared = Given::from(&kept).key_id()?;
  let held = |key| NewRecovery::Held { key, shown: true };
  let second = create("Ca dao", held(shared))?;
  let listed = CatalogKeys::list(store.path())?;
  let checked = |one: &CatalogKeys| one.recovery.as_ref().is_some_and(|r| r.checked.is_some());
  assert!(
    listed.len() == 2 && listed.iter().all(checked),
    "{listed:?}"
  );

  // Spent for one catalog, it still works for the other, once for each.
  let next = work.path().join("next.key");
  publisher.recover_catalog(first, &kept, &next)?;
  let again = publisher.recover_catalog(first, &kept, &work.path().join("a.key"));
  assert!(again.is_err());
  let same = publisher.recover_catalog(second, &kept, held(shared));
  assert!(same.is_err(), "the spent key cannot be the next one");
  publisher.recover_catalog(
    second,
    Given::Content(fs::read(&kept)?),
    &work.path().join("b.key"),
  )?;

  let signs = CatalogKeys::list(store.path())?[0].key;
  assert!(create("Chèo", held(signs)).is_err());
  owner.shutdown().await?;
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recovery_key_counts_as_backed_up_once_somebody_shows_a_copy() -> TestResult {
  let (work, store) = (tempfile::tempdir()?, tempfile::tempdir()?);
  let publisher = node(store.path(), "").await?;
  let written = work.path().join("recovery.key");
  let catalog = publisher.publisher().create_catalog(
    "Sử thi",
    "takedown@example.org",
    Default::default(),
    &written,
  )?;
  let recovery = || -> Result<RecoveryKey, Box<dyn Error>> {
    let keys = CatalogKeys::list(store.path())?;
    assert_eq!((keys.len(), keys[0].role), (1, KeyRole::Owner));
    Ok(keys[0].recovery.clone().ok_or("no recovery key")?)
  };
  let check = |copy: &Path| CatalogKeys::check_recovery_key(store.path(), catalog, copy);
  let first = recovery()?;
  assert_eq!((first.checked, first.present), (None, true));

  let wrong = work.path().join("wrong.key");
  fs::write(&wrong, [7; SECRET_KEY_LEN])?;
  assert!(check(&wrong).is_err());
  let beside = store.path().join("recovery.key");
  fs::copy(&written, &beside)?;
  assert!(check(&beside).is_err(), "a copy beside the owner key");
  assert_eq!(recovery()?.checked, None);

  // The key moves to a drive, and the drive comes back for the check.
  let drive = work.path().join("drive.key");
  fs::rename(&written, &drive)?;
  check(&drive)?;
  let checked = recovery()?;
  assert!(checked.checked.is_some() && !checked.present);

  // The next recovery key needs a backup of its own.
  let next = work.path().join("next.key");
  publisher
    .publisher()
    .recover_catalog(catalog, &drive, &next)?;
  let after = recovery()?;
  assert_ne!(after.id, first.id);
  assert_eq!((after.checked, after.written), (None, Some(next.clone())));
  assert!(check(&drive).is_err(), "a spent key");
  check(&next)?;
  assert!(recovery()?.checked.is_some());
  publisher.shutdown().await?;
  Ok(())
}
