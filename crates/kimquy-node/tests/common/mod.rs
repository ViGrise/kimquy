//! A publisher's catalog and helpers shared by the node tests.

#![allow(dead_code)]

pub mod mmdb;

use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;

use kimquy_catalog::{
  Branch, CatalogHead, CatalogId, Genesis, Header, HeaderChain, License, MergedView, PublicKey,
  PublisherParams, Record, SECRET_KEY_LEN, Signer, SigningKey,
};
use kimquy_content::ContentId;
use kimquy_erasure::LayoutId;
use kimquy_node::Catalogs;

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
      owner: PublicKey::of(&key("owner")).id(),
      recovery: PublicKey::of(&key("recovery")).id(),
    };
    let id = genesis.id()?;
    Ok(Self {
      genesis,
      id,
      branch: Branch::new(),
    })
  }

  /// Puts the owner key in the store folder `store`, whose node then
  /// publishes the catalog.
  pub fn own(&self, store: &Path) -> std::io::Result<()> {
    let folder = store.join("keys").join(self.id.to_string());
    std::fs::create_dir_all(&folder)?;
    std::fs::write(folder.join("owner.key"), key("owner").to_bytes())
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
      key: PublicKey::of(&key("owner")).id(),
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
    .map(|root| Ok((root.signer.id(), Branch::load(&catalogs.nodes(), root)?)))
    .collect::<Result<Vec<_>, Box<dyn Error>>>()?;
  Ok(MergedView::new(
    branches.iter().map(|(signer, branch)| (*signer, branch)),
  ))
}
