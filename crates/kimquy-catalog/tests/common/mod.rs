//! Fixed keys and entries shared by the catalog tests.

use std::collections::BTreeMap;

use kimquy_catalog::{
  CatalogError, CatalogId, Genesis, Header, License, PublicKey, PublisherParams, Record,
  RemovalReason, SECRET_KEY_LEN, Signer, SigningKey, SourceRef, Tombstone,
};
use kimquy_content::ContentId;
use kimquy_erasure::LayoutId;

/// A key derived from `name`, the same on every run.
#[allow(clippy::expect_used)]
pub fn key(name: &str) -> SigningKey {
  let mut secret = [0; SECRET_KEY_LEN];
  let mut hasher = blake3::Hasher::new();
  hasher
    .update(name.as_bytes())
    .finalize_xof()
    .fill(&mut secret);
  SigningKey::from_bytes(&secret).expect("any bytes are a secret key")
}

pub fn genesis(owner: &str, recovery: &str) -> Genesis {
  Genesis {
    owner: PublicKey::of(&key(owner)).id(),
    recovery: PublicKey::of(&key(recovery)).id(),
  }
}

/// A header signed by `owner` that lists `signers`.
pub fn header(
  catalog: CatalogId,
  owner: &str,
  seq: u64,
  signers: &[&str],
) -> Result<Header, CatalogError> {
  let mut header = Header::new(
    catalog,
    seq,
    1_800_000_000 + seq,
    "Public domain texts",
    "takedown@example.org",
  );
  header.signers = signers
    .iter()
    .map(|name| Signer {
      key: PublicKey::of(&key(name)).id(),
      label: (*name).into(),
    })
    .collect();
  header.sign(&key(owner))
}

pub fn content_id(n: u32) -> ContentId {
  ContentId(*blake3::hash(&n.to_le_bytes()).as_bytes())
}

/// A record for file `n`, published at `time`.
pub fn record(n: u32, time: u64) -> Record {
  Record {
    content_id: content_id(n),
    layout_id: LayoutId(*blake3::hash(format!("layout {n}").as_bytes()).as_bytes()),
    size: 1000 + u64::from(n),
    media_type: "text/plain".into(),
    path: format!("books/{n}.txt"),
    title: format!("Book {n}"),
    authors: vec!["Nguyễn Du".into()],
    date: Some("1820".into()),
    language: Some("vi".into()),
    description: None,
    identifiers: BTreeMap::from([("gutenberg".into(), n.to_string())]),
    sources: vec![SourceRef {
      scheme: "https".into(),
      id: format!("https://example.org/{n}.txt"),
    }],
    license: License::Spdx("CC0-1.0".into()),
    attribution: None,
    replication: PublisherParams::default(),
    replaces: None,
    added: time,
    time,
    extensions: Vec::new(),
  }
}

pub fn tombstone(n: u32, time: u64) -> Tombstone {
  Tombstone {
    key: content_id(n).0,
    reason: RemovalReason::Error,
    note: None,
    time,
    extensions: Vec::new(),
  }
}
