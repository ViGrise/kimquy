//! A node lists the catalogs it follows, and those a directory it follows
//! lists, that have fewer holders than shards per group.

mod common;

use std::error::Error;
use std::fs;
use std::path::Path;

use common::key;
use kimquy_catalog::{
  Branch, CatalogHead, CatalogId, CatalogKind, DirectoryEntry, Genesis, Header, HeaderChain,
  License, PublicKey, PublisherParams, Signer,
};
use kimquy_erasure::CodingParams;
use kimquy_node::{Catalogs, FileInfo, Node, NodeConfig};

type TestResult = Result<(), Box<dyn Error>>;

/// Commits a directory that lists `listed` into `catalogs`.
fn directory(catalogs: &Catalogs, listed: CatalogId) -> Result<CatalogId, Box<dyn Error>> {
  let owner = key("directory-owner");
  let genesis = Genesis {
    owner: PublicKey::of(&owner),
    recovery_key_hash: PublicKey::of(&key("directory-recovery")).hash(),
  };
  let id = genesis.id()?;
  let mut header = Header::new(id, 1, 1_800_000_001, "Libraries", "info@example.org");
  header.kind = CatalogKind::Directory;
  header.signers = vec![Signer {
    key: PublicKey::of(&owner),
    label: "main".into(),
  }];
  let header = header.sign(&owner)?;
  let mut branch = Branch::<DirectoryEntry>::new();
  branch.add(DirectoryEntry {
    catalog: listed,
    name: "Listed archive".into(),
    description: None,
    languages: vec![],
    homepage: None,
    license: License::Spdx("CC0-1.0".into()),
    attribution: None,
    added: 1_800_000_001,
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

/// Creates a 2+2 catalog with one file on `publisher`.
fn catalog(publisher: &Node, work: &Path, name: &str) -> Result<CatalogId, Box<dyn Error>> {
  let catalog = publisher.publisher().create_catalog(
    name,
    "takedown@example.org",
    PublisherParams {
      coding: Some(CodingParams::new(2, 2)?),
      ..PublisherParams::default()
    },
    &work.join(format!("{name}.key")),
  )?;
  let path = work.join(format!("{name}.txt"));
  fs::write(&path, name.repeat(1_000))?;
  publisher.publisher().publish_file(
    catalog,
    &path,
    FileInfo {
      path: format!("{name}.txt"),
      title: name.into(),
      media_type: None,
      license: License::Spdx("CC0-1.0".into()),
      attribution: None,
      sources: vec![],
    },
  )?;
  Ok(catalog)
}

#[tokio::test(flavor = "multi_thread")]
async fn catalogs_with_too_few_holders_are_listed() -> TestResult {
  let work = tempfile::tempdir()?;
  let publisher_folder = tempfile::tempdir()?;
  let publisher = Node::start(
    publisher_folder.path(),
    NodeConfig::parse(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n\n[storage]\nquota = \"1 GiB\"\n",
    )?,
  )
  .await?;
  let followed = catalog(&publisher, work.path(), "followed")?;
  let listed = catalog(&publisher, work.path(), "listed")?;
  publisher.upkeep().await?;

  let folder = tempfile::tempdir()?;
  let directory_id = directory(&Catalogs::open(folder.path())?, listed)?;
  let node = Node::start(
    folder.path(),
    NodeConfig::parse(&format!(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\nseeds = [\"{}\"]\n\n[catalog.\"{followed}\"]\nstorage.quota = 0\n\n[catalog.\"{directory_id}\"]\nstorage.quota = 0\n",
      publisher.network().invite()?
    ))?,
  )
  .await?;
  node.upkeep().await?;
  let needs = node.needs().await?;
  for catalog in [followed, listed] {
    let need = needs
      .iter()
      .find(|n| n.catalog == catalog)
      .ok_or("a catalog is missing")?;
    assert_eq!(
      (need.holders, need.needed, need.established),
      (1, 4, 0),
      "{need:?}"
    );
  }
  assert!(needs.iter().all(|n| n.catalog != directory_id));
  node.shutdown().await?;
  publisher.shutdown().await?;
  Ok(())
}
