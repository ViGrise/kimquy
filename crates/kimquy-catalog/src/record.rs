//! Records and tombstones, the entries of a branch's two trees.

use std::collections::BTreeMap;

use ciborium::Value;
use kimquy_content::ContentId;
use kimquy_content::cbor::{Fields, MapBuilder, as_text, canonical_bytes, decode_canonical};
use kimquy_erasure::LayoutId;

use crate::tree::Key;
use crate::{CatalogError, Entry, License, PublisherParams, check_count, check_len, ensure};

/// Largest encoded record or tombstone, in bytes, extensions included.
pub(crate) const MAX_ENTRY: usize = 64 * 1024;
const MAX_TITLE: usize = 1024;
const MAX_PATH: usize = 4096;
const MAX_MEDIA_TYPE: usize = 255;
const MAX_AUTHORS: usize = 64;
const MAX_AUTHOR: usize = 512;
const MAX_DATE: usize = 32;
const MAX_LANGUAGE: usize = 35;
const MAX_DESCRIPTION: usize = 16 * 1024;
const MAX_IDENTIFIERS: usize = 32;
const MAX_IDENTIFIER_KEY: usize = 64;
const MAX_IDENTIFIER: usize = 512;
const MAX_SOURCES: usize = 16;
const MAX_SOURCE_SCHEME: usize = 64;
const MAX_SOURCE_ID: usize = 2048;
const MAX_NOTE: usize = 2048;

/// An external source entry `(scheme, identifier)`, such as a BitTorrent
/// info hash or an HTTP URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRef {
  /// Source scheme, such as `btih` or `http`.
  pub scheme: String,
  /// Identifier within the scheme.
  pub id: String,
}

/// One file in a catalog, keyed by its ContentID.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
  /// BLAKE3 of the original file.
  pub content_id: ContentId,
  /// Hash of the layout record that holds the codec, coding parameters and shard hashes.
  pub layout_id: LayoutId,
  /// Length of the original file in bytes.
  pub size: u64,
  /// MIME type.
  pub media_type: String,
  /// Relative path and file name, as `kimquy mount` shows it.
  pub path: String,
  /// Title, required for search.
  pub title: String,
  /// Authors, for search.
  pub authors: Vec<String>,
  /// Publication date, ISO 8601 (`YYYY`, `YYYY-MM` or `YYYY-MM-DD`).
  pub date: Option<String>,
  /// Language of the content, a BCP 47 tag.
  pub language: Option<String>,
  /// Description, for search.
  pub description: Option<String>,
  /// Standard identifiers, such as `doi`, `isbn` and `arxiv`.
  pub identifiers: BTreeMap<String, String>,
  /// External sources of the file.
  pub sources: Vec<SourceRef>,
  /// License of the file. Always present.
  pub license: License,
  /// Credit text that licenses such as CC BY require.
  pub attribution: Option<String>,
  /// Overrides of the header's replication parameters for this file.
  pub replication: PublisherParams,
  /// ContentID of the earlier version of this file.
  pub replaces: Option<ContentId>,
  /// When the file was first published, in seconds since the Unix epoch.
  pub added: u64,
  /// When this version of the record was published, in seconds since the
  /// Unix epoch. The merged view compares records and tombstones by it.
  pub time: u64,
  /// `x-` extension keys, kept as decoded.
  pub extensions: Vec<(String, Value)>,
}

impl Record {
  /// Encodes the record after checking every field against the format's limits.
  pub fn encode(&self) -> Result<Vec<u8>, CatalogError> {
    self.check()?;
    let text_array =
      |items: &[String]| Value::Array(items.iter().map(|s| Value::Text(s.clone())).collect());
    let identifiers = (!self.identifiers.is_empty()).then(|| {
      Value::Map(
        self
          .identifiers
          .iter()
          .map(|(k, v)| (Value::Text(k.clone()), Value::Text(v.clone())))
          .collect(),
      )
    });
    let sources = (!self.sources.is_empty()).then(|| {
      Value::Array(
        self
          .sources
          .iter()
          .map(|s| {
            MapBuilder::new()
              .text("scheme", &s.scheme)
              .text("id", &s.id)
              .build()
          })
          .collect(),
      )
    });
    let text = |s: &Option<String>| s.as_ref().map(|s| Value::Text(s.clone()));
    let map = MapBuilder::new()
      .bytes("content_id", &self.content_id.0)
      .bytes("layout_id", &self.layout_id.0)
      .uint("size", self.size)
      .text("media_type", &self.media_type)
      .text("path", &self.path)
      .text("title", &self.title)
      .opt(
        "authors",
        (!self.authors.is_empty()).then(|| text_array(&self.authors)),
      )
      .opt("date", text(&self.date))
      .opt("language", text(&self.language))
      .opt("description", text(&self.description))
      .opt("identifiers", identifiers)
      .opt("sources", sources)
      .value("license", self.license.encode(self.attribution.as_deref())?)
      .opt(
        "replication",
        (!self.replication.is_empty())
          .then(|| self.replication.encode())
          .transpose()?,
      )
      .opt(
        "replaces",
        self.replaces.map(|c| Value::Bytes(c.0.to_vec())),
      )
      .uint("added", self.added)
      .uint("time", self.time)
      .extensions(&self.extensions);
    let bytes = canonical_bytes(map.build())?;
    ensure(bytes.len() <= MAX_ENTRY, || {
      format!("record is larger than {MAX_ENTRY} bytes")
    })?;
    Ok(bytes)
  }

  /// Decodes a record and checks it like [`Record::encode`].
  pub fn decode(bytes: &[u8]) -> Result<Self, CatalogError> {
    ensure(bytes.len() <= MAX_ENTRY, || {
      format!("record is larger than {MAX_ENTRY} bytes")
    })?;
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    let texts = |v: Option<Vec<Value>>, what: &str| {
      v.unwrap_or_default()
        .into_iter()
        .map(|v| as_text(v, what))
        .collect::<Result<Vec<_>, _>>()
    };
    let content_id = ContentId(fields.hash("content_id")?);
    let layout_id = LayoutId(fields.hash("layout_id")?);
    let size = fields.uint("size")?;
    let media_type = fields.text("media_type")?;
    let path = fields.text("path")?;
    let title = fields.text("title")?;
    let authors = texts(fields.array_opt("authors")?, "author")?;
    let date = fields.text_opt("date")?;
    let language = fields.text_opt("language")?;
    let description = fields.text_opt("description")?;
    let identifiers = match fields.take_opt("identifiers") {
      None => BTreeMap::new(),
      Some(value) => {
        let mut map = BTreeMap::new();
        for (key, value) in Fields::new(value)?.into_entries() {
          map.insert(key, as_text(value, "identifier")?);
        }
        map
      }
    };
    let sources = fields
      .array_opt("sources")?
      .unwrap_or_default()
      .into_iter()
      .map(|value| {
        let mut source = Fields::new(value)?;
        let entry = SourceRef {
          scheme: source.text("scheme")?,
          id: source.text("id")?,
        };
        crate::header::closed(source, "source")?;
        Ok(entry)
      })
      .collect::<Result<Vec<_>, CatalogError>>()?;
    let (license, attribution) = License::decode(fields.take("license")?)?;
    let replication = fields
      .take_opt("replication")
      .map(PublisherParams::decode)
      .transpose()?
      .unwrap_or_default();
    let replaces = fields.hash_opt("replaces")?.map(ContentId);
    let added = fields.uint("added")?;
    let time = fields.uint("time")?;
    let record = Self {
      content_id,
      layout_id,
      size,
      media_type,
      path,
      title,
      authors,
      date,
      language,
      description,
      identifiers,
      sources,
      license,
      attribution,
      replication,
      replaces,
      added,
      time,
      extensions: fields.finish()?,
    };
    record.check()?;
    Ok(record)
  }

  fn check(&self) -> Result<(), CatalogError> {
    check_len(&self.media_type, MAX_MEDIA_TYPE, "media_type")?;
    ensure(self.media_type.contains('/'), || {
      format!("media_type {:?} is not a MIME type", self.media_type)
    })?;
    check_len(&self.path, MAX_PATH, "path")?;
    check_path(&self.path)?;
    check_len(&self.title, MAX_TITLE, "title")?;
    ensure(!self.title.trim().is_empty(), || {
      "a record needs a title".into()
    })?;
    check_count(&self.authors, MAX_AUTHORS, "authors")?;
    for author in &self.authors {
      check_len(author, MAX_AUTHOR, "author")?;
    }
    if let Some(date) = &self.date {
      check_len(date, MAX_DATE, "date")?;
    }
    if let Some(language) = &self.language {
      check_len(language, MAX_LANGUAGE, "language")?;
    }
    if let Some(description) = &self.description {
      check_len(description, MAX_DESCRIPTION, "description")?;
    }
    ensure(self.identifiers.len() <= MAX_IDENTIFIERS, || {
      format!("identifiers has more than {MAX_IDENTIFIERS} entries")
    })?;
    for (key, value) in &self.identifiers {
      check_len(key, MAX_IDENTIFIER_KEY, "identifier name")?;
      check_len(value, MAX_IDENTIFIER, "identifier")?;
    }
    check_count(&self.sources, MAX_SOURCES, "sources")?;
    for source in &self.sources {
      check_len(&source.scheme, MAX_SOURCE_SCHEME, "source scheme")?;
      check_len(&source.id, MAX_SOURCE_ID, "source identifier")?;
    }
    ensure(self.replication.is_replication_only(), || {
      "a record overrides only replication parameters; coding and compression live in the layout record".into()
    })?;
    ensure(self.replaces != Some(self.content_id), || {
      "a record cannot replace itself".into()
    })?;
    ensure(self.added <= self.time, || {
      "a record is published after it was first added".into()
    })
  }
}

impl Entry for Record {
  const KIND: crate::CatalogKind = crate::CatalogKind::Content;
  const KEY_NAME: &'static str = "ContentID";

  fn key(&self) -> Key {
    self.content_id.0
  }

  fn time(&self) -> u64 {
    self.time
  }

  fn encode(&self) -> Result<Vec<u8>, CatalogError> {
    Record::encode(self)
  }

  fn decode(bytes: &[u8]) -> Result<Self, CatalogError> {
    Record::decode(bytes)
  }
}

/// Why an entry was removed from a catalog or put on a blocklist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemovalReason {
  /// A copyright complaint.
  Copyright,
  /// Another legal reason.
  Legal,
  /// Published by mistake.
  Error,
  /// Replaced by a newer version.
  Superseded,
  /// Any other reason; the note says which.
  Other,
}

impl RemovalReason {
  /// The reason's name on the wire and in commands.
  pub fn name(self) -> &'static str {
    match self {
      Self::Copyright => "copyright",
      Self::Legal => "legal",
      Self::Error => "error",
      Self::Superseded => "superseded",
      Self::Other => "other",
    }
  }

  /// The reason with name `name`.
  pub fn from_name(name: &str) -> Result<Self, CatalogError> {
    Ok(match name {
      "copyright" => Self::Copyright,
      "legal" => Self::Legal,
      "error" => Self::Error,
      "superseded" => Self::Superseded,
      "other" => Self::Other,
      other => {
        return Err(CatalogError::Invalid(format!(
          "unknown removal reason {other}"
        )));
      }
    })
  }
}

/// The removal of an entry from a catalog, filed under the entry's key.
#[derive(Debug, Clone, PartialEq)]
pub struct Tombstone {
  /// Key of the removed entry: a ContentID, or a CatalogID in a directory.
  pub key: Key,
  /// Why it was removed.
  pub reason: RemovalReason,
  /// Free text about the removal.
  pub note: Option<String>,
  /// When it was removed, in seconds since the Unix epoch.
  pub time: u64,
  /// `x-` extension keys, kept as decoded.
  pub extensions: Vec<(String, Value)>,
}

impl Tombstone {
  /// Encodes the tombstone.
  pub fn encode(&self) -> Result<Vec<u8>, CatalogError> {
    if let Some(note) = &self.note {
      check_len(note, MAX_NOTE, "tombstone note")?;
    }
    let map = MapBuilder::new()
      .bytes("key", &self.key)
      .text("reason", self.reason.name())
      .opt("note", self.note.as_ref().map(|n| Value::Text(n.clone())))
      .uint("time", self.time)
      .extensions(&self.extensions);
    let bytes = canonical_bytes(map.build())?;
    ensure(bytes.len() <= MAX_ENTRY, || {
      format!("tombstone is larger than {MAX_ENTRY} bytes")
    })?;
    Ok(bytes)
  }

  /// Decodes a tombstone.
  pub fn decode(bytes: &[u8]) -> Result<Self, CatalogError> {
    ensure(bytes.len() <= MAX_ENTRY, || {
      format!("tombstone is larger than {MAX_ENTRY} bytes")
    })?;
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    let tombstone = Self {
      key: fields.hash("key")?,
      reason: RemovalReason::from_name(&fields.text("reason")?)?,
      note: fields.text_opt("note")?,
      time: fields.uint("time")?,
      extensions: fields.finish()?,
    };
    if let Some(note) = &tombstone.note {
      check_len(note, MAX_NOTE, "tombstone note")?;
    }
    Ok(tombstone)
  }
}

/// A record path is relative, uses `/` between parts, and has no empty,
/// `.` or `..` part, so every reader places the file inside its mount.
fn check_path(path: &str) -> Result<(), CatalogError> {
  let valid = !path.is_empty()
    && !path.contains(['\\', '\0'])
    && path
      .split('/')
      .all(|part| !part.is_empty() && part != "." && part != "..");
  ensure(valid, || {
    format!("path {path:?} is not a relative path inside the catalog")
  })
}
