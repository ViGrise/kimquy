//! A publisher's catalog and helpers shared by the node tests.

#![allow(dead_code)]

pub mod mmdb;

use std::collections::BTreeMap;
use std::error::Error;

use kimquy_catalog::{
  Branch, CatalogHead, CatalogId, Genesis, Header, HeaderChain, License, MergedView, PublicKey,
  PublisherParams, Record, Signer, SigningKey,
};
use kimquy_content::ContentId;
use kimquy_erasure::LayoutId;
use kimquy_node::Catalogs;

pub fn key(name: &str) -> SigningKey {
  SigningKey::from_bytes(blake3::hash(name.as_bytes()).as_bytes())
}

pub fn record(n: u32, time: u64) -> Record {
  Record {
    content_id: ContentId(*blake3::hash(&n.to_le_bytes()).as_bytes()),
    layout_id: LayoutId([1; 32]),
    size: 1000,
    media_type: "text/plain".into(),
    path: format!("texts/{n}.txt"),
    title: format!("Text {n}"),
    authors: vec![],
    date: None,
    language: None,
    description: None,
    identifiers: BTreeMap::new(),
    sources: vec![],
    license: License::Spdx("CC0-1.0".into()),
    attribution: None,
    replication: PublisherParams::default(),
    replaces: None,
    added: time,
    time,
    extensions: vec![],
  }
}

pub struct Publisher {
  pub genesis: Genesis,
  pub id: CatalogId,
  pub branch: Branch,
}

impl Publisher {
  pub fn new() -> Result<Self, Box<dyn Error>> {
    let genesis = Genesis {
      owner: PublicKey::of(&key("owner")),
      recovery_key_hash: PublicKey::of(&key("recovery")).hash(),
    };
    let id = genesis.id()?;
    Ok(Self {
      genesis,
      id,
      branch: Branch::new(),
    })
  }

  /// Signs header and branch version `seq` into `catalogs`.
  pub fn commit(&self, catalogs: &Catalogs, seq: u64) -> Result<(), Box<dyn Error>> {
    let mut header = Header::new(
      self.id,
      seq,
      1_800_000_000 + seq,
      "Open texts",
      "takedown@example.org",
    );
    header.signers = vec![Signer {
      key: PublicKey::of(&key("owner")),
      label: "main".into(),
    }];
    let header = header.sign(&key("owner"))?;
    let root = self.branch.commit(
      &mut catalogs.nodes(),
      &key("owner"),
      self.id,
      seq,
      1_800_000_000 + seq,
    )?;
    let verified = HeaderChain {
      genesis: self.genesis.clone(),
      headers: vec![header],
      resets: vec![],
    }
    .verify()?;
    catalogs.merge_head(&CatalogHead::new(&verified, self.genesis.clone(), [&root]))?;
    Ok(())
  }
}

pub fn view(catalogs: &Catalogs, id: &CatalogId) -> Result<MergedView, Box<dyn Error>> {
  let head = catalogs.head(id)?.ok_or("no head")?;
  let (_, roots) = head.verify()?;
  let branches = roots
    .iter()
    .map(|root| Ok((root.signer, Branch::load(&catalogs.nodes(), root)?)))
    .collect::<Result<Vec<_>, Box<dyn Error>>>()?;
  Ok(MergedView::new(
    branches.iter().map(|(signer, branch)| (*signer, branch)),
  ))
}
