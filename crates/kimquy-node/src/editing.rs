//! Changes the owner of a catalog makes to its header: what it says about the
//! catalog, and who else may publish in it.

use std::fs;
use std::path::Path;

use kimquy_catalog::{
  BranchRoot, CatalogHead, CatalogId, Header, HeaderChain, Kept, KeyId, PublicKey, PublisherParams,
  Revoked, Signer, SigningKey,
};

use crate::ownership::{
  find_key, kept_root, name_kept_roots, owner_key, read_key, signer_key_path, verified_head,
  write_secret,
};
use crate::publish::now;
use crate::{Catalogs, NodeError};

/// What to change in a catalog's header. Fields left `None` stay as they are.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CatalogEdit {
  /// Name shown to people who browse or subscribe.
  pub name: Option<String>,
  /// Address for copyright complaints.
  pub contact: Option<String>,
  /// Description; an empty one removes it.
  pub description: Option<String>,
  /// Home page of the publisher; an empty one removes it.
  pub homepage: Option<String>,
  /// Main languages of the content, as BCP 47 tags.
  pub languages: Option<Vec<String>>,
  /// Publisher parameters to set for files published from now on; those left
  /// unset stay as they are.
  pub defaults: PublisherParams,
}

/// A signer of a catalog, as its header and head show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignerDetails {
  /// The signer's key.
  pub key: KeyId,
  /// Who holds the key.
  pub label: String,
  /// Whether the key owns the catalog.
  pub owner: bool,
  /// Version of its current branch; `None` when it published nothing yet.
  pub version: Option<u64>,
}

/// Who controls a catalog, and what this node may do in it.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogDetails {
  /// The current header.
  pub header: Header,
  /// The keys that may publish.
  pub signers: Vec<SignerDetails>,
  /// The key with which this node publishes in the catalog.
  pub own_key: Option<KeyId>,
  /// Whether that key owns the catalog.
  pub owned: bool,
}

impl CatalogDetails {
  /// Reads the details of `catalog` from the store folder `store`; `None`
  /// when it keeps no head of it.
  pub fn read(store: &Path, catalog: CatalogId) -> Result<Option<Self>, NodeError> {
    let Some(head) = Catalogs::open(store)?.head(&catalog)? else {
      return Ok(None);
    };
    let (verified, roots) = head.verify()?;
    let own_key = find_key(store, &verified)?.map(|found| PublicKey::of(&found.key).id());
    let signers = verified
      .header
      .signers
      .iter()
      .map(|signer| SignerDetails {
        key: signer.key,
        label: signer.label.clone(),
        owner: signer.key == verified.owner,
        version: version_of(&roots, &signer.key),
      })
      .collect();
    Ok(Some(Self {
      owned: own_key == Some(verified.owner),
      own_key,
      signers,
      header: verified.header,
    }))
  }
}

/// The version of the branch of `key` among `roots`.
fn version_of(roots: &[BranchRoot], key: &KeyId) -> Option<u64> {
  let root = roots.iter().find(|root| root.signer.id() == *key)?;
  Some(root.seq)
}

/// Signs the next header of `catalog` after `change`. Only its owner can.
fn update_header(
  store: &Path,
  catalogs: &Catalogs,
  catalog: CatalogId,
  change: impl FnOnce(&mut Header, &KeyId, &[BranchRoot]) -> Result<(), NodeError>,
) -> Result<(), NodeError> {
  let (head, verified, roots) = verified_head(catalogs, catalog)?;
  let owner = owner_key(store, &verified)?;
  let mut header = verified.header.clone();
  change(&mut header, &verified.owner, &roots)?;
  header.seq += 1;
  header.time = now().max(header.time);
  name_kept_roots(&mut header, &roots)?;
  let mut headers = head.headers;
  headers.push(header.sign(&owner)?);
  let after = HeaderChain {
    genesis: head.genesis.clone(),
    headers,
    resets: head.resets,
  }
  .verify()?;
  catalogs.merge_head(&CatalogHead::new(&after, head.genesis, &roots))?;
  Ok(())
}

pub(crate) fn edit(
  store: &Path,
  catalogs: &Catalogs,
  catalog: CatalogId,
  edit: CatalogEdit,
) -> Result<(), NodeError> {
  update_header(store, catalogs, catalog, |header, _, _| {
    let optional = |text: String| Some(text).filter(|text| !text.trim().is_empty());
    if let Some(name) = edit.name {
      header.name = name;
    }
    if let Some(contact) = edit.contact {
      header.contact = contact;
    }
    if let Some(description) = edit.description {
      header.description = optional(description);
    }
    if let Some(homepage) = edit.homepage {
      header.homepage = optional(homepage);
    }
    if let Some(languages) = edit.languages {
      header.languages = languages;
    }
    header.defaults = edit.defaults.over(&header.defaults);
    Ok(())
  })
}

/// The key with which this node asks to publish in `catalog`, made on first
/// use. The owner adds its KeyID to the signers, so the key itself never
/// leaves the node. A key that was revoked is replaced.
pub(crate) fn signer_key(
  store: &Path,
  catalogs: &Catalogs,
  catalog: CatalogId,
) -> Result<KeyId, NodeError> {
  let path = signer_key_path(store, &catalog);
  if let Some(head) = catalogs.head(&catalog)? {
    let verified = head.verify()?.0;
    if let Some(found) = find_key(store, &verified)? {
      return Ok(PublicKey::of(&found.key).id());
    }
    if path.exists() {
      let key = PublicKey::of(&read_key(&path)?).id();
      if verified.header.revoked.iter().any(|r| r.key == key) {
        fs::remove_file(&path)?;
      }
    }
  }
  if !path.exists() {
    write_secret(&path, &SigningKey::generate()?.to_bytes())?;
  }
  Ok(PublicKey::of(&read_key(&path)?).id())
}

pub(crate) fn add_signer(
  store: &Path,
  catalogs: &Catalogs,
  catalog: CatalogId,
  key: KeyId,
  label: String,
) -> Result<(), NodeError> {
  update_header(store, catalogs, catalog, |header, _, _| {
    if header.signer(&key).is_some() {
      return Err(NodeError::Refused(format!(
        "{key} is a signer of this catalog already"
      )));
    }
    if header.revoked.iter().any(|revoked| revoked.key == key) {
      return Err(NodeError::Refused(format!(
        "{key} was revoked; its node makes a new key with kimquy signer key"
      )));
    }
    header.signers.push(Signer { key, label });
    Ok(())
  })
}

pub(crate) fn revoke_signer(
  store: &Path,
  catalogs: &Catalogs,
  catalog: CatalogId,
  key: KeyId,
  discard: bool,
) -> Result<(), NodeError> {
  update_header(store, catalogs, catalog, |header, owner, roots| {
    if header.signer(&key).is_none() {
      return Err(NodeError::Refused(format!(
        "{key} is not a signer of this catalog"
      )));
    }
    if key == *owner {
      return Err(NodeError::Refused(
        "the owner key cannot be revoked; kimquy catalog recover replaces it".into(),
      ));
    }
    header.signers.retain(|signer| signer.key != key);
    header.revoked.push(Revoked {
      key,
      kept: if discard {
        Kept::Nothing
      } else {
        kept_root(roots, &key)?
      },
    });
    Ok(())
  })
}
