//! Several nodes publish in one catalog, its owner changes what it says, and
//! nodes publish directories and blocklists.

use std::error::Error;
use std::fs;
use std::path::Path;

use kimquy_catalog::{
  BlockEntry, CatalogId, CatalogKind, DirectoryEntry, License, Record, RemovalReason,
};
use kimquy_content::ContentId;
use kimquy_node::{
  CatalogDetails, CatalogEdit, FileInfo, ListingInfo, Node, NodeConfig, NodeError,
};

type TestResult = Result<(), Box<dyn Error>>;

async fn node(folder: &Path, extra: &str) -> Result<Node, Box<dyn Error>> {
  let config = format!("[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n{extra}");
  Ok(Node::start(folder, NodeConfig::parse(&config)?).await?)
}

fn publish(
  node: &Node,
  catalog: CatalogId,
  folder: &Path,
  name: &str,
) -> Result<ContentId, NodeError> {
  let file = folder.join(name);
  fs::write(&file, format!("{name}\n").repeat(300))?;
  node.publisher().publish_file(
    catalog,
    &file,
    FileInfo {
      path: name.into(),
      title: name.into(),
      media_type: None,
      license: License::Spdx("CC0-1.0".into()),
      attribution: None,
      sources: vec![],
    },
  )
}

fn titles(node: &Node, catalog: CatalogId) -> Result<Vec<String>, Box<dyn Error>> {
  let (_, view) = node.catalogs().view::<Record>(&catalog)?.ok_or("no head")?;
  let mut titles: Vec<String> = view.iter().map(|(_, v)| v.entry.title.clone()).collect();
  titles.sort();
  Ok(titles)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_node_publishes_until_it_is_revoked() -> TestResult {
  let work = tempfile::tempdir()?;
  let owner_store = tempfile::tempdir()?;
  let owner = node(owner_store.path(), "").await?;
  let recovery = work.path().join("recovery.key");
  let catalog = owner.publisher().create_catalog(
    "Thư viện",
    "takedown@example.org",
    Default::default(),
    &recovery,
  )?;
  publish(&owner, catalog, work.path(), "owner.txt")?;
  owner.upkeep().await?;

  let laptop_store = tempfile::tempdir()?;
  let laptop = node(
    laptop_store.path(),
    &format!(
      "seeds = [\"{}\"]\n\n[catalog.\"{catalog}\"]\nstorage.quota = 0\n",
      owner.network().invite()?
    ),
  )
  .await?;
  laptop.upkeep().await?;
  let key = laptop.publisher().signer_key(catalog)?;
  assert_eq!(laptop.publisher().signer_key(catalog)?, key);
  assert!(matches!(
    publish(&laptop, catalog, work.path(), "early.txt"),
    Err(NodeError::Refused(_))
  ));

  owner
    .publisher()
    .add_signer(catalog, key, "laptop".into())?;
  owner.upkeep().await?;
  laptop.upkeep().await?;
  let from_laptop = publish(&laptop, catalog, work.path(), "laptop.txt")?;
  assert!(
    laptop
      .publisher()
      .edit_catalog(catalog, CatalogEdit::default())
      .is_err(),
    "a signer that is not the owner changes no header"
  );
  laptop.upkeep().await?;
  owner.upkeep().await?;
  assert_eq!(titles(&owner, catalog)?, ["laptop.txt", "owner.txt"]);

  // The owner removes the other node's file, and both see it gone.
  owner
    .publisher()
    .unpublish_file(catalog, from_laptop, RemovalReason::Error, None)?;
  owner.upkeep().await?;
  laptop.upkeep().await?;
  assert_eq!(titles(&laptop, catalog)?, ["owner.txt"]);
  publish(&laptop, catalog, work.path(), "second.txt")?;
  laptop.upkeep().await?;
  owner.upkeep().await?;

  // A new owner key keeps the other signer and its files.
  owner
    .publisher()
    .recover_catalog(catalog, &recovery, &work.path().join("next.key"))?;
  assert_eq!(titles(&owner, catalog)?, ["owner.txt", "second.txt"]);

  owner.publisher().revoke_signer(catalog, key, false)?;
  assert_eq!(titles(&owner, catalog)?, ["owner.txt", "second.txt"]);
  owner.upkeep().await?;
  laptop.upkeep().await?;
  assert!(publish(&laptop, catalog, work.path(), "late.txt").is_err());
  assert!(
    owner
      .publisher()
      .add_signer(catalog, key, "laptop".into())
      .is_err(),
    "a revoked key does not come back"
  );
  let fresh = laptop.publisher().signer_key(catalog)?;
  assert_ne!(fresh, key);
  owner
    .publisher()
    .add_signer(catalog, fresh, "laptop".into())?;
  owner.publisher().revoke_signer(catalog, fresh, true)?;

  let details = CatalogDetails::read(owner_store.path(), catalog)?.ok_or("no details")?;
  assert!(details.owned && details.signers.len() == 1);
  owner.shutdown().await?;
  laptop.shutdown().await?;
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn an_edit_changes_what_is_given_and_keeps_the_rest() -> TestResult {
  let work = tempfile::tempdir()?;
  let store = tempfile::tempdir()?;
  let owner = node(store.path(), "").await?;
  let catalog = owner.publisher().create_catalog(
    "Thư viện",
    "old@example.org",
    Default::default(),
    &work.path().join("recovery.key"),
  )?;
  publish(&owner, catalog, work.path(), "one.txt")?;
  let edit = |contact: Option<&str>, description: Option<&str>| CatalogEdit {
    contact: contact.map(Into::into),
    description: description.map(Into::into),
    ..CatalogEdit::default()
  };
  let publisher = owner.publisher();
  publisher.edit_catalog(catalog, edit(Some("new@example.org"), Some("Sách")))?;
  publisher.edit_catalog(catalog, edit(None, None))?;
  let read = || -> Result<_, Box<dyn Error>> {
    let details = CatalogDetails::read(store.path(), catalog)?.ok_or("no details")?;
    Ok(details.header)
  };
  let header = read()?;
  assert_eq!(
    (header.name.as_str(), header.contact.as_str()),
    ("Thư viện", "new@example.org")
  );
  assert_eq!(header.description.as_deref(), Some("Sách"));
  publisher.edit_catalog(catalog, edit(None, Some("")))?;
  assert_eq!(read()?.description, None);
  assert!(
    publisher
      .edit_catalog(catalog, edit(Some(" "), None))
      .is_err(),
    "a catalog keeps an address for complaints"
  );
  assert_eq!(titles(&owner, catalog)?, ["one.txt"]);
  owner.shutdown().await?;
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_publishes_a_directory_and_a_blocklist() -> TestResult {
  let work = tempfile::tempdir()?;
  let store = tempfile::tempdir()?;
  let owner = node(store.path(), "").await?;
  let publisher = owner.publisher();
  let create = |kind: CatalogKind| {
    publisher.create(
      kind,
      kind.name(),
      "takedown@example.org",
      Default::default(),
      &work.path().join(format!("{}.key", kind.name())),
    )
  };
  let books = create(CatalogKind::Content)?;
  let directory = create(CatalogKind::Directory)?;
  let blocklist = create(CatalogKind::Blocklist)?;
  let file = publish(&owner, books, work.path(), "one.txt")?;

  publisher.list_catalog(directory, books, ListingInfo::default())?;
  let stranger = CatalogId([7; 32]);
  assert!(
    publisher
      .list_catalog(directory, stranger, ListingInfo::default())
      .is_err(),
    "a catalog this node does not know needs a name"
  );
  let named = ListingInfo {
    name: Some("Elsewhere".into()),
    description: None,
  };
  publisher.list_catalog(directory, stranger, named)?;
  let listed = || -> Result<Vec<String>, Box<dyn Error>> {
    let (_, view) = owner
      .catalogs()
      .view::<DirectoryEntry>(&directory)?
      .ok_or("no head")?;
    let mut names: Vec<String> = view.iter().map(|(_, v)| v.entry.name.clone()).collect();
    names.sort();
    Ok(names)
  };
  assert_eq!(listed()?, ["Elsewhere", "content"]);
  publisher.unlist_catalog(directory, stranger)?;
  assert!(publisher.unlist_catalog(directory, stranger).is_err());
  assert_eq!(listed()?, ["content"]);

  let blocked = || -> Result<usize, Box<dyn Error>> {
    let (_, view) = owner
      .catalogs()
      .view::<BlockEntry>(&blocklist)?
      .ok_or("no head")?;
    Ok(view.len())
  };
  publisher.block(blocklist, file, RemovalReason::Copyright, None)?;
  assert_eq!(blocked()?, 1);
  publisher.unblock(blocklist, file)?;
  assert_eq!(blocked()?, 0);

  // Each kind takes its own entries alone.
  assert!(publish(&owner, directory, work.path(), "two.txt").is_err());
  assert!(
    publisher
      .block(books, file, RemovalReason::Other, None)
      .is_err()
  );
  // Files are listed beside a directory that holds entries, and a round
  // finds nothing wrong with any of the three.
  let listing = kimquy_node::Request::StoreList {
    catalog: None,
    after: None,
  };
  let kimquy_node::Reply::Listing(listing) = owner.commands().apply(listing)? else {
    return Err("no listing".into());
  };
  assert_eq!(listing.files.len(), 1);
  let report = owner.upkeep().await?;
  assert!(
    report
      .failed
      .iter()
      .all(|(_, reason)| !reason.contains("invalid")),
    "{:?}",
    report.failed
  );
  owner.shutdown().await?;
  Ok(())
}
