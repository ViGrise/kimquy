//! Local search for Kimquy.
//!
//! The client builds a full-text index (Tantivy) from the merged view of the
//! catalogs it subscribes to, metadata-only subscriptions included. Queries
//! never leave the machine. The index is a cache: it is rebuilt from the
//! catalogs, so losing it loses nothing. See `docs/design.md`, section 7.

use std::fmt;
use std::ops::{Bound, RangeInclusive};
use std::path::Path;

use kimquy_catalog::{CatalogId, DirectoryEntry, MergedView, Record};
use kimquy_content::write_hex;
use tantivy::collector::TopDocs;
use tantivy::directory::MmapDirectory;
use tantivy::query::{BooleanQuery, Occur, Query, QueryParser, RangeQuery, TermQuery};
use tantivy::schema::{
  FAST, Field, INDEXED, IndexRecordOption, STORED, STRING, Schema, TextFieldIndexing, TextOptions,
  Value,
};
use tantivy::tokenizer::{AsciiFoldingFilter, LowerCaser, SimpleTokenizer, TextAnalyzer};
use tantivy::{Index, IndexReader, IndexWriter, ReloadPolicy, TantivyDocument, Term};

/// Version of the index layout. A new version builds a new index beside the
/// old one, which is a cache and may be deleted.
pub const INDEX_VERSION: u32 = 1;

const TOKENIZER: &str = "kimquy";
const WRITER_MEMORY: usize = 50_000_000;
const FILE: &str = "file";
const CATALOG: &str = "catalog";

/// Errors from the search index.
#[derive(Debug, thiserror::Error)]
pub enum SearchError {
  /// Tantivy failed to read or write the index.
  #[error("search index error: {0}")]
  Index(#[from] tantivy::TantivyError),
  /// The index folder could not be opened.
  #[error("cannot open the search index folder: {0}")]
  Folder(#[from] tantivy::directory::error::OpenDirectoryError),
  /// The index has not been built yet.
  #[error("the search index has not been built yet; run the node first")]
  NotBuilt,
  /// The index was opened read-only.
  #[error("the search index is open read-only")]
  ReadOnly,
  /// Creating the index folder failed.
  #[error("I/O error: {0}")]
  Io(#[from] std::io::Error),
}

/// What a hit is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HitKind {
  /// A file listed by a content catalog.
  File {
    /// The file's ContentID, in hexadecimal.
    content_id: String,
    /// Its path under `kimquy mount`.
    path: String,
    /// Its MIME type.
    media_type: String,
    /// Its length in bytes.
    size: u64,
  },
  /// A catalog listed by a directory.
  Catalog {
    /// The listed catalog's CatalogID, in hexadecimal.
    catalog_id: String,
  },
}

/// One search result.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
  /// The catalog that lists the hit, in hexadecimal.
  pub catalog: String,
  /// File or listed catalog.
  pub kind: HitKind,
  /// Title of the file, or name of the listed catalog.
  pub title: String,
  /// License id of the entry.
  pub license: String,
  /// Relevance score; higher is better.
  pub score: f32,
}

/// A search: free text plus optional filters.
#[derive(Debug, Clone, Default)]
pub struct Search {
  /// Words to find in titles, authors, descriptions, paths and identifiers.
  /// Every word must match; accents and case are ignored.
  pub text: String,
  /// Only entries of this catalog.
  pub catalog: Option<CatalogId>,
  /// Only entries with this license id, such as `CC0-1.0` or `public-domain`.
  pub license: Option<String>,
  /// Only entries in this language (BCP 47 tag).
  pub language: Option<String>,
  /// Only files of this MIME type.
  pub media_type: Option<String>,
  /// Only files whose `date` falls in these years.
  pub years: Option<RangeInclusive<i64>>,
  /// Only files whose size in bytes is in this range.
  pub size: Option<RangeInclusive<u64>>,
  /// Listed catalogs (from directories) instead of files.
  pub catalogs: bool,
  /// Most hits to return; 20 when zero.
  pub limit: usize,
}

#[derive(Clone, Copy)]
struct Fields {
  kind: Field,
  catalog: Field,
  key: Field,
  title: Field,
  authors: Field,
  description: Field,
  path: Field,
  identifiers: Field,
  license: Field,
  language: Field,
  media_type: Field,
  size: Field,
  year: Field,
}

impl Fields {
  fn schema() -> (Schema, Self) {
    let mut builder = Schema::builder();
    let indexing = TextFieldIndexing::default()
      .set_tokenizer(TOKENIZER)
      .set_index_option(IndexRecordOption::WithFreqsAndPositions);
    let text = TextOptions::default().set_indexing_options(indexing);
    let stored_text = text.clone().set_stored();
    let fields = Self {
      kind: builder.add_text_field("kind", STRING | STORED),
      catalog: builder.add_text_field("catalog", STRING | STORED),
      key: builder.add_text_field("key", STRING | STORED),
      title: builder.add_text_field("title", stored_text.clone()),
      authors: builder.add_text_field("authors", text.clone()),
      description: builder.add_text_field("description", text.clone()),
      path: builder.add_text_field("path", stored_text),
      identifiers: builder.add_text_field("identifiers", text),
      license: builder.add_text_field("license", STRING | STORED),
      language: builder.add_text_field("language", STRING),
      media_type: builder.add_text_field("media_type", STRING | STORED),
      size: builder.add_u64_field("size", INDEXED | STORED | FAST),
      year: builder.add_i64_field("year", INDEXED | FAST),
    };
    (builder.build(), fields)
  }
}

/// The local full-text index of subscribed catalogs.
pub struct SearchIndex {
  index: Index,
  reader: IndexReader,
  /// `None` for a read-only index, which another process writes.
  writer: Option<IndexWriter>,
  fields: Fields,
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

  /// Runs `search` and returns the best hits first.
  pub fn search(&self, search: &Search) -> Result<Vec<Hit>, SearchError> {
    let f = self.fields;
    let parser = {
      let mut parser = QueryParser::for_index(
        &self.index,
        vec![f.title, f.authors, f.description, f.path, f.identifiers],
      );
      parser.set_conjunction_by_default();
      parser.set_field_boost(f.title, 3.0);
      parser
    };
    // Lenient parsing reads stray quotes or colons in typed text as words.
    let (text, _) = parser.parse_query_lenient(&search.text);
    let exact = |field, value: &str| -> Box<dyn Query> {
      Box::new(TermQuery::new(
        Term::from_field_text(field, value),
        IndexRecordOption::Basic,
      ))
    };
    let mut clauses = vec![
      (Occur::Must, text),
      (
        Occur::Must,
        exact(f.kind, if search.catalogs { CATALOG } else { FILE }),
      ),
    ];
    let filters = [
      (f.catalog, search.catalog.map(|c| Hex(&c.0).to_string())),
      (f.license, search.license.clone()),
      (f.language, search.language.clone()),
      (f.media_type, search.media_type.clone()),
    ];
    for (field, value) in filters {
      if let Some(value) = value {
        clauses.push((Occur::Must, exact(field, &value)));
      }
    }
    if let Some(years) = &search.years {
      let bound = |year| Bound::Included(Term::from_field_i64(f.year, year));
      clauses.push((
        Occur::Must,
        Box::new(RangeQuery::new(bound(*years.start()), bound(*years.end()))),
      ));
    }
    if let Some(size) = &search.size {
      let bound = |size| Bound::Included(Term::from_field_u64(f.size, size));
      clauses.push((
        Occur::Must,
        Box::new(RangeQuery::new(bound(*size.start()), bound(*size.end()))),
      ));
    }
    let limit = if search.limit == 0 { 20 } else { search.limit };
    let searcher = self.reader.searcher();
    let top = searcher.search(
      &BooleanQuery::new(clauses),
      &TopDocs::with_limit(limit).order_by_score(),
    )?;
    top
      .into_iter()
      .map(|(score, address)| {
        let doc: TantivyDocument = searcher.doc(address)?;
        let text = |field| {
          doc
            .get_first(field)
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string()
        };
        let kind = if text(f.kind) == CATALOG {
          HitKind::Catalog {
            catalog_id: text(f.key),
          }
        } else {
          HitKind::File {
            content_id: text(f.key),
            path: text(f.path),
            media_type: text(f.media_type),
            size: doc
              .get_first(f.size)
              .and_then(|v| v.as_u64())
              .unwrap_or_default(),
          }
        };
        Ok(Hit {
          catalog: text(f.catalog),
          kind,
          title: text(f.title),
          license: text(f.license),
          score,
        })
      })
      .collect()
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

struct Hex<'a>(&'a [u8]);

impl fmt::Display for Hex<'_> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write_hex(f, self.0)
  }
}

/// Lowercases and folds accents, so "nguyen du" finds "Nguyễn Du".
fn register_analyzer(index: &Index) {
  let analyzer = TextAnalyzer::builder(SimpleTokenizer::default())
    .filter(LowerCaser)
    .filter(AsciiFoldingFilter)
    .build();
  index.tokenizers().register(TOKENIZER, analyzer);
}
