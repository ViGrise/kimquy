//! The index of subscribed catalogs: opening, updating and removing entries.

use std::path::Path;

use kimquy_catalog::{CatalogId, DirectoryEntry, MergedView, Record};
use tantivy::directory::MmapDirectory;
use tantivy::{Index, IndexReader, IndexWriter, ReloadPolicy, TantivyDocument, Term};

use crate::schema::{CATALOG, FILE, Fields, Hex, register_analyzer};
use crate::{INDEX_VERSION, SearchError};

const WRITER_MEMORY: usize = 50_000_000;

/// The local full-text index of subscribed catalogs.
pub struct SearchIndex {
  pub(crate) index: Index,
  pub(crate) reader: IndexReader,
  /// `None` for a read-only index, which another process writes.
  writer: Option<IndexWriter>,
  pub(crate) fields: Fields,
}

impl SearchIndex {
  /// Opens the index in `folder`, creating it when missing.
  pub fn open(folder: &Path) -> Result<Self, SearchError> {
    let folder = folder.join(format!("v{INDEX_VERSION}"));
    std::fs::create_dir_all(&folder)?;
    let (schema, fields) = Fields::schema();
    Self::new(
      Index::open_or_create(MmapDirectory::open(&folder)?, schema)?,
      fields,
    )
  }

  /// Opens the index in `folder` for searching only, while another process,
  /// such as the running node, writes it. Answers follow the writer's
  /// commits.
  pub fn open_read_only(folder: &Path) -> Result<Self, SearchError> {
    let folder = folder.join(format!("v{INDEX_VERSION}"));
    if !folder.exists() {
      return Err(SearchError::NotBuilt);
    }
    let (_, fields) = Fields::schema();
    let index = Index::open(MmapDirectory::open(&folder)?)?;
    register_analyzer(&index);
    let reader = index
      .reader_builder()
      .reload_policy(ReloadPolicy::OnCommitWithDelay)
      .try_into()?;
    Ok(Self {
      index,
      reader,
      writer: None,
      fields,
    })
  }

  /// An index held in memory.
  pub fn in_memory() -> Result<Self, SearchError> {
    let (schema, fields) = Fields::schema();
    Self::new(Index::create_in_ram(schema), fields)
  }

  fn new(index: Index, fields: Fields) -> Result<Self, SearchError> {
    register_analyzer(&index);
    let reader = index
      .reader_builder()
      .reload_policy(ReloadPolicy::Manual)
      .try_into()?;
    let writer = Some(index.writer_with_num_threads(1, WRITER_MEMORY)?);
    Ok(Self {
      index,
      reader,
      writer,
      fields,
    })
  }

  /// Replaces the entries of content catalog `catalog` with the files of `view`.
  pub fn update_catalog(
    &mut self,
    catalog: CatalogId,
    view: &MergedView<Record>,
  ) -> Result<(), SearchError> {
    self.delete_catalog(catalog)?;
    let f = self.fields;
    for (_, visible) in view.iter() {
      let record = &visible.entry;
      let mut doc = self.base_doc(
        FILE,
        catalog,
        &record.content_id.0,
        &record.title,
        record.license.id(),
      );
      for author in &record.authors {
        doc.add_text(f.authors, author);
      }
      if let Some(description) = &record.description {
        doc.add_text(f.description, description);
      }
      doc.add_text(f.path, &record.path);
      for (scheme, id) in &record.identifiers {
        doc.add_text(f.identifiers, format!("{scheme} {id}"));
      }
      if let Some(language) = &record.language {
        doc.add_text(f.language, language);
      }
      doc.add_text(f.media_type, &record.media_type);
      doc.add_u64(f.size, record.size);
      if let Some(year) = record.date.as_deref().and_then(year_of) {
        doc.add_i64(f.year, year);
      }
      self.writer()?.add_document(doc)?;
    }
    self.commit()
  }

  /// Replaces the entries of directory `catalog` with the catalogs of `view`.
  pub fn update_directory(
    &mut self,
    catalog: CatalogId,
    view: &MergedView<DirectoryEntry>,
  ) -> Result<(), SearchError> {
    self.delete_catalog(catalog)?;
    let f = self.fields;
    for (_, visible) in view.iter() {
      let entry = &visible.entry;
      let mut doc = self.base_doc(
        CATALOG,
        catalog,
        &entry.catalog.0,
        &entry.name,
        entry.license.id(),
      );
      if let Some(description) = &entry.description {
        doc.add_text(f.description, description);
      }
      for language in &entry.languages {
        doc.add_text(f.language, language);
      }
      self.writer()?.add_document(doc)?;
    }
    self.commit()
  }

  /// Drops every entry of `catalog`, as when the node unsubscribes.
  pub fn remove_catalog(&mut self, catalog: CatalogId) -> Result<(), SearchError> {
    self.delete_catalog(catalog)?;
    self.commit()
  }

  fn base_doc(
    &self,
    kind: &str,
    catalog: CatalogId,
    key: &[u8],
    title: &str,
    license: &str,
  ) -> TantivyDocument {
    let f = self.fields;
    let mut doc = TantivyDocument::default();
    doc.add_text(f.kind, kind);
    doc.add_text(f.catalog, Hex(&catalog.0).to_string());
    doc.add_text(f.key, Hex(key).to_string());
    doc.add_text(f.title, title);
    doc.add_text(f.license, license);
    doc
  }

  fn writer(&mut self) -> Result<&mut IndexWriter, SearchError> {
    self.writer.as_mut().ok_or(SearchError::ReadOnly)
  }

  fn delete_catalog(&mut self, catalog: CatalogId) -> Result<(), SearchError> {
    let term = Term::from_field_text(self.fields.catalog, &Hex(&catalog.0).to_string());
    self.writer()?.delete_term(term);
    Ok(())
  }

  fn commit(&mut self) -> Result<(), SearchError> {
    self.writer()?.commit()?;
    self.reader.reload()?;
    Ok(())
  }
}

/// The year of an ISO 8601 date (`YYYY`, `YYYY-MM` or `YYYY-MM-DD`), with a
/// leading `-` for years before year 0.
fn year_of(date: &str) -> Option<i64> {
  let (sign, rest) = date.strip_prefix('-').map_or((1, date), |rest| (-1, rest));
  let year = rest.split('-').next()?;
  if year.len() < 4 || !year.bytes().all(|b| b.is_ascii_digit()) {
    return None;
  }
  year.parse::<i64>().ok().map(|year| sign * year)
}
