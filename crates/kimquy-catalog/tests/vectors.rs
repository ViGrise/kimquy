//! Format test vectors: the exact bytes of a genesis, header, reset, record,
//! directory entry, block entry, tombstone, branch root and catalog head built from fixed keys, and the tree roots of a
//! fixed branch. A failure means the on-wire format changed, which needs a
//! format version bump and a decision-log entry.

mod common;

use std::error::Error;
use std::fs;
use std::path::PathBuf;

use common::{genesis, header, key, record, tombstone};
use kimquy_catalog::tree::MemoryNodes;
use kimquy_catalog::{
  BlockEntry, Branch, CatalogHead, DirectoryEntry, Entry, HeaderChain, Jurisdictions, License,
  PublicKey, PublisherParams, RemovalReason, Reset, Successor,
};
use kimquy_erasure::CodingParams;
use serde_json::{Value, json};

fn hex(bytes: &[u8]) -> String {
  bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn actual() -> Result<Value, Box<dyn Error>> {
  let genesis = genesis("vector-owner", "vector-recovery");
  let id = genesis.id()?;

  let mut header = header(id, "vector-owner", 1, &["vector-owner", "vector-laptop"])?;
  header.languages = vec!["vi".into(), "en".into()];
  header.defaults = PublisherParams {
    coding: Some(CodingParams::new(10, 30)?),
    healing_threshold: Some(36),
    ..PublisherParams::default()
  };
  header.successor = Some(Successor::sign(&key("vector-owner-2"), id, 1)?);
  let header = header.sign(&key("vector-owner"))?;

  let reset = Reset::sign(
    &key("vector-recovery"),
    id,
    1,
    1,
    PublicKey::of(&key("vector-owner-3")),
    PublicKey::of(&key("vector-recovery-2")).hash(),
    1_900_000_000,
  )?;

  let mut public_domain = record(1, 1_800_000_100);
  public_domain.license = License::PublicDomain {
    basis: "published before 1929".into(),
    jurisdictions: Jurisdictions::countries(vec!["US".into()]).ok_or("jurisdictions")?,
  };
  public_domain.attribution = Some("Project Gutenberg".into());
  public_domain.replication.healing_threshold = Some(38);
  let removed = tombstone(2, 1_800_000_200);

  let mut branch = Branch::new();
  for n in 1..=100 {
    branch.add(if n == 1 {
      public_domain.clone()
    } else {
      record(n, 1_800_000_000)
    })?;
  }
  branch.remove(removed.clone())?;
  let root = branch.commit(
    &mut MemoryNodes::new(),
    &key("vector-laptop"),
    id,
    3,
    1_800_000_300,
  )?;

  let listing = DirectoryEntry {
    catalog: id,
    name: "Public domain texts".into(),
    description: Some("Books whose copyright has expired".into()),
    languages: vec!["vi".into()],
    homepage: Some("https://example.org".into()),
    license: License::Spdx("CC0-1.0".into()),
    attribution: None,
    added: 1_800_000_400,
    time: 1_800_000_400,
    extensions: Vec::new(),
  };
  let block = BlockEntry {
    content_id: common::content_id(3),
    reason: RemovalReason::Copyright,
    note: Some("complaint 2026-17".into()),
    license: License::Spdx("CC0-1.0".into()),
    time: 1_800_000_500,
    extensions: Vec::new(),
  };

  let mut current = common::header(id, "vector-owner", 2, &["vector-owner", "vector-laptop"])?;
  current.time = 1_800_000_600;
  let current = current.sign(&key("vector-owner"))?;
  let verified = HeaderChain {
    genesis: genesis.clone(),
    headers: vec![current],
    resets: vec![],
  }
  .verify()?;
  let catalog_head = CatalogHead::new(&verified, genesis.clone(), [&root]);

  Ok(json!({
    "catalog_head": hex(&catalog_head.encode()?),
    "directory_entry": hex(&listing.encode()?),
    "block_entry": hex(&block.encode()?),
    "catalog_id": id.to_string(),
    "genesis": hex(&genesis.encode()?),
    "header": hex(&header.encode()?),
    "reset": hex(&reset.encode()?),
    "record": hex(&public_domain.encode()?),
    "tombstone": hex(&removed.encode()?),
    "branch_root": hex(&root.encode()?),
    "records_tree": root.records.to_string(),
    "tombstones_tree": root.tombstones.to_string(),
  }))
}

#[test]
fn catalog_vectors_match() -> Result<(), Box<dyn Error>> {
  let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/catalog-v1.json");
  let expected: Value = serde_json::from_str(&fs::read_to_string(path)?)?;
  let actual = actual()?;
  assert_eq!(
    actual,
    expected,
    "actual vectors:\n{}",
    serde_json::to_string_pretty(&actual)?
  );
  Ok(())
}
