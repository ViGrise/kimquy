//! Index schema, text analysis and the hexadecimal display of keys.

use std::fmt;

use kimquy_content::write_hex;
use tantivy::Index;
use tantivy::schema::{
  FAST, Field, INDEXED, IndexRecordOption, STORED, STRING, Schema, TextFieldIndexing, TextOptions,
};
use tantivy::tokenizer::{
  AsciiFoldingFilter, LowerCaser, TextAnalyzer, Token, TokenStream, Tokenizer,
};

const TOKENIZER: &str = "kimquy";
pub(crate) const FILE: &str = "file";
pub(crate) const CATALOG: &str = "catalog";

#[derive(Clone, Copy)]
pub(crate) struct Fields {
  pub(crate) kind: Field,
  pub(crate) catalog: Field,
  pub(crate) key: Field,
  /// Catalog and key together, which name one entry of the index.
  pub(crate) entry: Field,
  /// What the entry was built from; an entry with the same stamp is kept.
  pub(crate) stamp: Field,
  pub(crate) title: Field,
  pub(crate) authors: Field,
  pub(crate) description: Field,
  pub(crate) path: Field,
  pub(crate) identifiers: Field,
  /// The text of a file the node keeps whole.
  pub(crate) contents: Field,
  pub(crate) license: Field,
  pub(crate) language: Field,
  pub(crate) media_type: Field,
  pub(crate) size: Field,
  pub(crate) year: Field,
}

impl Fields {
  pub(crate) fn schema() -> (Schema, Self) {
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
      entry: builder.add_text_field("entry", STRING),
      stamp: builder.add_text_field("stamp", STORED),
      title: builder.add_text_field("title", stored_text.clone()),
      authors: builder.add_text_field("authors", text.clone()),
      description: builder.add_text_field("description", text.clone()),
      path: builder.add_text_field("path", stored_text),
      identifiers: builder.add_text_field("identifiers", text.clone()),
      contents: builder.add_text_field("contents", text),
      license: builder.add_text_field("license", STRING | STORED),
      language: builder.add_text_field("language", STRING),
      media_type: builder.add_text_field("media_type", STRING | STORED),
      size: builder.add_u64_field("size", INDEXED | STORED | FAST),
      year: builder.add_i64_field("year", INDEXED | FAST),
    };
    (builder.build(), fields)
  }
}

pub(crate) struct Hex<'a>(pub(crate) &'a [u8]);

impl fmt::Display for Hex<'_> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write_hex(f, self.0)
  }
}

/// Lowercases and folds accents, so "nguyen du" finds "Nguyễn Du".
pub(crate) fn analyzer() -> TextAnalyzer {
  TextAnalyzer::builder(Words::default())
    .filter(LowerCaser)
    .filter(AsciiFoldingFilter)
    .build()
}

pub(crate) fn register_analyzer(index: &Index) {
  index.tokenizers().register(TOKENIZER, analyzer());
}

/// Splits text into words of letters and digits. An accent that follows its
/// letter as a character of its own, as macOS writes file names, is part of
/// the word and left out of it.
#[derive(Clone, Default)]
struct Words {
  token: Token,
}

struct WordStream<'a> {
  chars: std::iter::Peekable<std::str::CharIndices<'a>>,
  token: &'a mut Token,
}

/// Whether `c` is a combining accent of the Latin, Greek and Cyrillic scripts.
fn is_accent(c: char) -> bool {
  ('\u{300}'..='\u{36f}').contains(&c)
}

impl Tokenizer for Words {
  type TokenStream<'a> = WordStream<'a>;

  fn token_stream<'a>(&'a mut self, text: &'a str) -> WordStream<'a> {
    self.token.reset();
    WordStream {
      chars: text.char_indices().peekable(),
      token: &mut self.token,
    }
  }
}

impl TokenStream for WordStream<'_> {
  fn advance(&mut self) -> bool {
    self.token.text.clear();
    self.token.position = self.token.position.wrapping_add(1);
    while self.chars.next_if(|(_, c)| !c.is_alphanumeric()).is_some() {}
    let Some((start, _)) = self.chars.peek().copied() else {
      return false;
    };
    self.token.offset_from = start;
    while let Some((at, c)) = self
      .chars
      .next_if(|(_, c)| c.is_alphanumeric() || is_accent(*c))
    {
      self.token.offset_to = at + c.len_utf8();
      if !is_accent(c) {
        self.token.text.push(c);
      }
    }
    true
  }

  fn token(&self) -> &Token {
    self.token
  }

  fn token_mut(&mut self) -> &mut Token {
    self.token
  }
}
