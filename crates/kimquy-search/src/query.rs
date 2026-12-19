//! Searches, filters and hits: running a query against the index.

use std::ops::{Bound, RangeInclusive};

use kimquy_catalog::CatalogId;
use tantivy::collector::TopDocs;
use tantivy::query::{BooleanQuery, Occur, Query, QueryParser, RangeQuery, TermQuery};
use tantivy::schema::{IndexRecordOption, Value};
use tantivy::{TantivyDocument, Term};

use crate::SearchError;
use crate::index::SearchIndex;
use crate::schema::{CATALOG, FILE, Hex};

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
  /// Words to find in titles, authors, descriptions, paths, identifiers
  /// and indexed contents.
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

impl SearchIndex {
  /// Runs `search` and returns the best hits first.
  pub fn search(&self, search: &Search) -> Result<Vec<Hit>, SearchError> {
    let f = self.fields;
    let parser = {
      let mut parser = QueryParser::for_index(
        &self.index,
        vec![
          f.title,
          f.authors,
          f.description,
          f.path,
          f.identifiers,
          f.contents,
        ],
      );
      parser.set_conjunction_by_default();
      parser.set_field_boost(f.title, 3.0);
      parser.set_field_boost(f.contents, 0.5);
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
}
