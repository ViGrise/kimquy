//! Entries of directory catalogs and blocklist feeds.

use ciborium::Value;
use kimquy_content::ContentId;
use kimquy_content::cbor::{Fields, MapBuilder, as_text, canonical_bytes, decode_canonical};

use crate::record::{MAX_ENTRY, RemovalReason};
use crate::tree::Key;
use crate::{CatalogError, CatalogId, CatalogKind, Entry, License, check_count, check_len, ensure};

const MAX_NAME: usize = 256;
const MAX_DESCRIPTION: usize = 16 * 1024;
const MAX_HOMEPAGE: usize = 2048;
const MAX_LANGUAGES: usize = 32;
const MAX_LANGUAGE: usize = 35;
const MAX_NOTE: usize = 2048;

/// A catalog listed by a directory, keyed by its CatalogID. Listing a
/// catalog never subscribes anyone to it.
#[derive(Debug, Clone, PartialEq)]
pub struct DirectoryEntry {
  /// The listed catalog.
  pub catalog: CatalogId,
  /// Its name.
  pub name: String,
  /// What it holds.
  pub description: Option<String>,
  /// Main languages of its content, as BCP 47 tags.
  pub languages: Vec<String>,
  /// Home page of its publisher.
  pub homepage: Option<String>,
  /// License of the entry text.
  pub license: License,
  /// Credit text that the license requires.
  pub attribution: Option<String>,
  /// When the catalog was first listed, in seconds since the Unix epoch.
  pub added: u64,
  /// When this version of the entry was published, in seconds since the Unix epoch.
  pub time: u64,
  /// `x-` extension keys, kept as decoded.
  pub extensions: Vec<(String, Value)>,
}

impl Entry for DirectoryEntry {
  const KIND: CatalogKind = CatalogKind::Directory;
  const KEY_NAME: &'static str = "CatalogID";

  fn key(&self) -> Key {
    self.catalog.0
  }

  fn time(&self) -> u64 {
    self.time
  }

  fn encode(&self) -> Result<Vec<u8>, CatalogError> {
    self.check()?;
    let text = |s: &Option<String>| s.as_ref().map(|s| Value::Text(s.clone()));
    let languages = (!self.languages.is_empty()).then(|| {
      Value::Array(
        self
          .languages
          .iter()
          .map(|l| Value::Text(l.clone()))
          .collect(),
      )
    });
    let map = MapBuilder::new()
      .bytes("catalog", &self.catalog.0)
      .text("name", &self.name)
      .opt("description", text(&self.description))
      .opt("languages", languages)
      .opt("homepage", text(&self.homepage))
      .value("license", self.license.encode(self.attribution.as_deref())?)
      .uint("added", self.added)
      .uint("time", self.time)
      .extensions(&self.extensions);
    bounded(canonical_bytes(map.build())?, "directory entry")
  }

  fn decode(bytes: &[u8]) -> Result<Self, CatalogError> {
    check_size(bytes.len(), "directory entry")?;
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    let catalog = CatalogId(fields.hash("catalog")?);
    let name = fields.text("name")?;
    let description = fields.text_opt("description")?;
    let languages = fields
      .array_opt("languages")?
      .unwrap_or_default()
      .into_iter()
      .map(|v| as_text(v, "language"))
      .collect::<Result<_, _>>()?;
    let homepage = fields.text_opt("homepage")?;
    let (license, attribution) = License::decode(fields.take("license")?)?;
    let entry = Self {
      catalog,
      name,
      description,
      languages,
      homepage,
      license,
      attribution,
      added: fields.uint("added")?,
      time: fields.uint("time")?,
      extensions: fields.finish()?,
    };
    entry.check()?;
    Ok(entry)
  }
}

impl DirectoryEntry {
  fn check(&self) -> Result<(), CatalogError> {
    check_len(&self.name, MAX_NAME, "name")?;
    ensure(!self.name.trim().is_empty(), || {
      "a directory entry needs a name".into()
    })?;
    if let Some(description) = &self.description {
      check_len(description, MAX_DESCRIPTION, "description")?;
    }
    if let Some(homepage) = &self.homepage {
      check_len(homepage, MAX_HOMEPAGE, "homepage")?;
    }
    check_count(&self.languages, MAX_LANGUAGES, "languages")?;
    for language in &self.languages {
      check_len(language, MAX_LANGUAGE, "language")?;
    }
    ensure(self.added <= self.time, || {
      "an entry is published after it was first added".into()
    })
  }
}

/// A ContentID that a blocklist feed asks its followers to refuse. A
/// tombstone for the ContentID lifts the block. A feed never affects nodes
/// that do not follow it.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockEntry {
  /// The blocked content.
  pub content_id: ContentId,
  /// Why it is blocked.
  pub reason: RemovalReason,
  /// Free text about the block, such as the complaint it answers.
  pub note: Option<String>,
  /// License of the entry text.
  pub license: License,
  /// When this version of the entry was published, in seconds since the Unix epoch.
  pub time: u64,
  /// `x-` extension keys, kept as decoded.
  pub extensions: Vec<(String, Value)>,
}

impl Entry for BlockEntry {
  const KIND: CatalogKind = CatalogKind::Blocklist;
  const KEY_NAME: &'static str = "ContentID";

  fn key(&self) -> Key {
    self.content_id.0
  }

  fn time(&self) -> u64 {
    self.time
  }

  fn encode(&self) -> Result<Vec<u8>, CatalogError> {
    if let Some(note) = &self.note {
      check_len(note, MAX_NOTE, "block note")?;
    }
    let map = MapBuilder::new()
      .bytes("content_id", &self.content_id.0)
      .text("reason", self.reason.name())
      .opt("note", self.note.as_ref().map(|n| Value::Text(n.clone())))
      .value("license", self.license.encode(None)?)
      .uint("time", self.time)
      .extensions(&self.extensions);
    bounded(canonical_bytes(map.build())?, "block entry")
  }

  fn decode(bytes: &[u8]) -> Result<Self, CatalogError> {
    check_size(bytes.len(), "block entry")?;
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    let entry = Self {
      content_id: ContentId(fields.hash("content_id")?),
      reason: RemovalReason::from_name(&fields.text("reason")?)?,
      note: fields.text_opt("note")?,
      license: {
        let (license, attribution) = License::decode(fields.take("license")?)?;
        ensure(attribution.is_none(), || {
          "a block entry takes no attribution".into()
        })?;
        license
      },
      time: fields.uint("time")?,
      extensions: fields.finish()?,
    };
    if let Some(note) = &entry.note {
      check_len(note, MAX_NOTE, "block note")?;
    }
    Ok(entry)
  }
}

fn bounded(bytes: Vec<u8>, what: &str) -> Result<Vec<u8>, CatalogError> {
  check_size(bytes.len(), what)?;
  Ok(bytes)
}

fn check_size(len: usize, what: &str) -> Result<(), CatalogError> {
  ensure(len <= MAX_ENTRY, || {
    format!("{what} is larger than {MAX_ENTRY} bytes")
  })
}
