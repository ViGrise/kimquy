//! Format test vectors: the exact bytes of a genesis, header, reset, owner request, record,
//! directory entry, block entry, tombstone, branch root and catalog head built from fixed keys, and the tree roots of a
//! fixed branch. A failure means the on-wire format changed, which needs a
//! format version bump. ML-DSA signatures differ each time, so signed structures
//! match when everything but the signatures does, and the signatures verify.

mod common;

use std::error::Error;
use std::fs;
use std::path::PathBuf;

use ciborium::Value as Cbor;
use common::{genesis, header, key, record, tombstone};
use kimquy_catalog::tree::MemoryNodes;
use kimquy_catalog::{
  BlockEntry, Branch, BranchRoot, CatalogHead, DirectoryEntry, Entry, Genesis, Header, HeaderChain,
  Jurisdictions, License, OwnerRequest, PublicKey, PublisherParams, RemovalReason, Reset,
  Successor,
};
use kimquy_content::cbor::decode_canonical;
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
    PublicKey::of(&key("vector-owner-3")).id(),
    PublicKey::of(&key("vector-recovery-2")).id(),
    1_900_000_000,
  )?;

  let owner_request = OwnerRequest::sign(&key("vector-owner-2"), id, 1)?;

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
    "owner_request": hex(&owner_request.encode()?),
    "record": hex(&public_domain.encode()?),
    "tombstone": hex(&removed.encode()?),
    "branch_root": hex(&root.encode()?),
    "records_tree": root.records.to_string(),
    "tombstones_tree": root.tombstones.to_string(),
  }))
}

/// `bytes` with every signature replaced by its length, in the structures
/// inside it too.
fn unsigned(bytes: &[u8]) -> Result<Cbor, Box<dyn Error>> {
  fn strip(value: Cbor) -> Cbor {
    match value {
      Cbor::Map(entries) => Cbor::Map(
        entries
          .into_iter()
          .map(|(key, value)| match (&key, &value) {
            (Cbor::Text(name), Cbor::Bytes(signature)) if name == "signature" => {
              (key, Cbor::from(signature.len() as u64))
            }
            _ => (key, strip(value)),
          })
          .collect(),
      ),
      Cbor::Array(items) => Cbor::Array(items.into_iter().map(strip).collect()),
      Cbor::Bytes(inner) => match decode_canonical(&inner) {
        Ok(map @ Cbor::Map(_)) => strip(map),
        _ => Cbor::Bytes(inner),
      },
      other => other,
    }
  }
  Ok(strip(decode_canonical(bytes)?))
}

fn bytes(vectors: &Value, name: &str) -> Result<Vec<u8>, Box<dyn Error>> {
  let text = vectors[name].as_str().ok_or(name.to_string())?;
  (0..text.len())
    .step_by(2)
    .map(|i| Ok(u8::from_str_radix(&text[i..i + 2], 16)?))
    .collect()
}

#[test]
fn the_signatures_of_the_vectors_hold() -> Result<(), Box<dyn Error>> {
  let vectors: Value = serde_json::from_str(&fs::read_to_string(path())?)?;
  let genesis = Genesis::decode(&bytes(&vectors, "genesis")?)?;
  let handoff = Header::decode(&bytes(&vectors, "header")?)?;
  let reset = Reset::decode(&bytes(&vectors, "reset")?)?;
  let mut chain = HeaderChain {
    genesis,
    headers: vec![handoff],
    resets: vec![],
  };
  let verified = chain.verify()?;
  assert_eq!(verified.owner, PublicKey::of(&key("vector-owner-2")).id());
  chain.resets.push(reset);
  let mut taken_back = header(verified.id, "vector-owner-3", 2, &[])?;
  taken_back.time += 1;
  chain.headers.push(taken_back.sign(&key("vector-owner-3"))?);
  assert_eq!(chain.verify()?.epoch, 1);

  let request = OwnerRequest::decode(&bytes(&vectors, "owner_request")?)?;
  assert_eq!(request.catalog, verified.id);
  assert_eq!(request.successor.key.id(), verified.owner);

  let (_, roots) = CatalogHead::decode(&bytes(&vectors, "catalog_head")?)?.verify()?;
  assert_eq!(roots.len(), 1);
  BranchRoot::decode(&bytes(&vectors, "branch_root")?)?.verify_signature()?;
  Ok(())
}

fn path() -> PathBuf {
  PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/catalog-v2.json")
}

#[test]
fn catalog_vectors_match() -> Result<(), Box<dyn Error>> {
  let expected: Value = serde_json::from_str(&fs::read_to_string(path())?)?;
  let actual = actual()?;
  let shown = || serde_json::to_string_pretty(&actual).unwrap_or_default();
  for name in [
    "catalog_head",
    "header",
    "reset",
    "owner_request",
    "branch_root",
  ] {
    assert_eq!(
      unsigned(&bytes(&actual, name)?)?,
      unsigned(&bytes(&expected, name)?)?,
      "{name}, actual vectors:\n{}",
      shown()
    );
  }
  for name in [
    "directory_entry",
    "block_entry",
    "catalog_id",
    "genesis",
    "record",
    "tombstone",
    "records_tree",
    "tombstones_tree",
  ] {
    assert_eq!(
      actual[name],
      expected[name],
      "{name}, actual vectors:\n{}",
      shown()
    );
  }
  Ok(())
}
