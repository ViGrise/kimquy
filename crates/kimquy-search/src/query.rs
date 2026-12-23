//! Searches, filters and hits: running a query against the index.

use std::ops::{Bound, RangeInclusive};

use kimquy_catalog::CatalogId;
use tantivy::collector::TopDocs;
use tantivy::query::{BooleanQuery, BoostQuery, Occur, PhraseQuery, Query, RangeQuery, TermQuery};
use tantivy::schema::{IndexRecordOption, Value};
use tantivy::{TantivyDocument, Term};

use crate::SearchError;
use crate::index::SearchIndex;
use crate::schema::{CATALOG, FILE, Hex, analyzer};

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
  /// Every word must match, and words in double quotes must follow each
  /// other; accents and case are ignored. Without words the filters decide.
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

/// Words of one search that count; the rest are left out.
const MAX_WORDS: usize = 64;

impl SearchIndex {
  /// A query for each word of `text`, and for each run of words in double
  /// quotes, which must follow each other. Text from strangers comes here, so
  /// it has no other syntax: a grammar that nests can be made to nest without
  /// end.
  fn words(&self, text: &str) -> Vec<Box<dyn Query>> {
    let f = self.fields;
    let fields = [
      (f.title, 3.0),
      (f.authors, 1.0),
      (f.description, 1.0),
      (f.path, 1.0),
      (f.identifiers, 1.0),
      (f.contents, 0.5),
    ];
    let mut analyzer = analyzer();
    let mut left = MAX_WORDS;
    let mut queries: Vec<Box<dyn Query>> = Vec::new();
    for (part, text) in text.split('"').enumerate() {
      let mut words = Vec::new();
      analyzer
        .token_stream(text)
        .process(&mut |token| words.push(token.text.clone()));
      words.truncate(left);
      left -= words.len();
      let quoted = part % 2 == 1;
      let runs: Vec<&[String]> = if quoted && words.len() > 1 {
        vec![&words]
      } else {
        words.chunks(1).collect()
      };
      for run in runs {
        let in_fields = fields.map(|(field, boost)| -> (Occur, Box<dyn Query>) {
          let mut terms = run.iter().map(|word| Term::from_field_text(field, word));
          let query: Box<dyn Query> = match (run.len(), terms.next()) {
            (1, Some(term)) => Box::new(TermQuery::new(term, IndexRecordOption::WithFreqs)),
            (_, first) => Box::new(PhraseQuery::new(first.into_iter().chain(terms).collect())),
          };
          (Occur::Should, Box::new(BoostQuery::new(query, boost)))
        });
        queries.push(Box::new(BooleanQuery::new(in_fields.into())));
      }
    }
    queries
  }

  /// Runs `search` and returns the best hits first.
  pub fn search(&self, search: &Search) -> Result<Vec<Hit>, SearchError> {
    let f = self.fields;
    let exact = |field, value: &str| -> Box<dyn Query> {
      Box::new(TermQuery::new(
        Term::from_field_text(field, value),
        IndexRecordOption::Basic,
      ))
    };
    let mut clauses = vec![(
      Occur::Must,
      exact(f.kind, if search.catalogs { CATALOG } else { FILE }),
    )];
    if !search.text.trim().is_empty() {
      let words = self.words(&search.text);
      if words.is_empty() {
        return Ok(Vec::new());
      }
      clauses.extend(words.into_iter().map(|word| (Occur::Must, word)));
    }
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
