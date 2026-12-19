//! The index of subscribed catalogs: opening, updating and removing entries.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use kimquy_catalog::{CatalogId, DirectoryEntry, Entry, MergedView, Record};
use kimquy_content::ContentId;
use tantivy::collector::DocSetCollector;
use tantivy::directory::MmapDirectory;
use tantivy::query::TermQuery;
use tantivy::schema::{IndexRecordOption, Value};
use tantivy::{Index, IndexReader, IndexWriter, ReloadPolicy, TantivyDocument, Term};

use crate::contents::{Format, format_of, text_of};
use crate::schema::{CATALOG, FILE, Fields, Hex, register_analyzer};
use crate::{INDEX_VERSION, PdfReader, SearchError};

const WRITER_MEMORY: usize = 50_000_000;

/// The local full-text index of subscribed catalogs.
pub struct SearchIndex {
  pub(crate) index: Index,
  pub(crate) reader: IndexReader,
  /// `None` for a read-only index, which another process writes.
  writer: Option<IndexWriter>,
  pub(crate) fields: Fields,
  pdf: Option<PdfReader>,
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
      pdf: None,
    })
  }

  /// Has the index take the text of PDF files, read by `reader`.
  pub fn read_pdfs_with(&mut self, reader: PdfReader) {
    self.pdf = Some(reader);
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
      pdf: None,
    })
  }

  /// Brings the entries of content catalog `catalog` in line with the files
  /// of `view`. `whole` gives the path of a file whose contents are indexed
  /// too, if they are text. Entries that stay the same are kept, so a
  /// file's contents are read once. Reading contents stops at `until`;
  /// returns whether every file's were read, and a later update reads the
  /// rest.
  pub fn update_catalog(
    &mut self,
    catalog: CatalogId,
    view: &MergedView<Record>,
    whole: &dyn Fn(ContentId) -> Option<PathBuf>,
    until: Instant,
  ) -> Result<bool, SearchError> {
    let mut complete = true;
    let mut earlier = self.stamps(catalog)?;
    let f = self.fields;
    for (_, visible) in view.iter() {
      let record = &visible.entry;
      let mut contents = format_of(&record.media_type)
        .filter(|format| *format != Format::Pdf || self.pdf.is_some())
        .and_then(|format| whole(record.content_id).map(|path| (path, format)));
      let mut stamp = stamp_of(record, contents.is_some())?;
      let kept = earlier.remove(&Hex(&record.content_id.0).to_string());
      if kept.as_ref() != Some(&stamp) && contents.is_some() && Instant::now() >= until {
        complete = false;
        contents = None;
        stamp = stamp_of(record, false)?;
      }
      if kept.as_ref() == Some(&stamp) {
        continue;
      }
      self.delete_entry(catalog, &record.content_id.0)?;
      let mut doc = self.base_doc(
        FILE,
        catalog,
        &record.content_id.0,
        &record.title,
        record.license.id(),
      );
      doc.add_text(f.stamp, stamp);
      // A file that cannot be read is found by its record alone.
      if let Some(text) =
        contents.and_then(|(path, format)| text_of(&path, format, self.pdf.as_ref()).ok())
      {
        doc.add_text(f.contents, text);
      }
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
    self.drop_entries(catalog, earlier)?;
    Ok(complete)
  }

  /// Brings the entries of directory `catalog` in line with the catalogs of
  /// `view`.
  pub fn update_directory(
    &mut self,
    catalog: CatalogId,
    view: &MergedView<DirectoryEntry>,
  ) -> Result<(), SearchError> {
    let mut earlier = self.stamps(catalog)?;
    let f = self.fields;
    for (_, visible) in view.iter() {
      let entry = &visible.entry;
      let stamp = stamp_of(entry, false)?;
      if earlier.remove(&Hex(&entry.catalog.0).to_string()) == Some(stamp.clone()) {
        continue;
      }
      self.delete_entry(catalog, &entry.catalog.0)?;
      let mut doc = self.base_doc(
        CATALOG,
        catalog,
        &entry.catalog.0,
        &entry.name,
        entry.license.id(),
      );
      doc.add_text(f.stamp, stamp);
      if let Some(description) = &entry.description {
        doc.add_text(f.description, description);
      }
      for language in &entry.languages {
        doc.add_text(f.language, language);
      }
      self.writer()?.add_document(doc)?;
    }
    self.drop_entries(catalog, earlier)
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
    doc.add_text(f.entry, entry_name(catalog, key));
    doc.add_text(f.title, title);
    doc.add_text(f.license, license);
    doc
  }

  /// The stamps of the entries of `catalog`, by entry key in hexadecimal.
  fn stamps(&self, catalog: CatalogId) -> Result<HashMap<String, String>, SearchError> {
    let f = self.fields;
    let query = TermQuery::new(
      Term::from_field_text(f.catalog, &Hex(&catalog.0).to_string()),
      IndexRecordOption::Basic,
    );
    let searcher = self.reader.searcher();
    let mut stamps = HashMap::new();
    for address in searcher.search(&query, &DocSetCollector)? {
      let doc: TantivyDocument = searcher.doc(address)?;
      let text = |field| doc.get_first(field).and_then(|v| v.as_str());
      if let (Some(key), Some(stamp)) = (text(f.key), text(f.stamp)) {
        stamps.insert(key.to_string(), stamp.to_string());
      }
    }
    Ok(stamps)
  }

  fn delete_entry(&mut self, catalog: CatalogId, key: &[u8]) -> Result<(), SearchError> {
    let term = Term::from_field_text(self.fields.entry, &entry_name(catalog, key));
    self.writer()?.delete_term(term);
    Ok(())
  }

  /// Drops the entries of `catalog` whose keys are left in `gone`, and
  /// commits the update.
  fn drop_entries(
    &mut self,
    catalog: CatalogId,
    gone: HashMap<String, String>,
  ) -> Result<(), SearchError> {
    for key in gone.keys() {
      let name = format!("{}/{key}", Hex(&catalog.0));
      let term = Term::from_field_text(self.fields.entry, &name);
      self.writer()?.delete_term(term);
    }
    self.commit()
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

fn entry_name(catalog: CatalogId, key: &[u8]) -> String {
  format!("{}/{}", Hex(&catalog.0), Hex(key))
}

/// What an index entry is built from: the catalog entry, and whether the
/// file's contents are in it. Contents never change under one ContentID.
fn stamp_of(entry: &impl Entry, contents: bool) -> Result<String, SearchError> {
  let hash = ContentId::of_reader(&entry.encode()?[..])?;
  Ok(format!("{hash}{}", if contents { "+contents" } else { "" }))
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
