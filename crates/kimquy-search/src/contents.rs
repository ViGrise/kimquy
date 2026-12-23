//! The text of a file's contents, for the index: plain text, HTML, XML and PDF.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use crate::PdfReader;

/// Most bytes of a file whose text is indexed; the rest of a longer file
/// is left out.
pub const MAX_CONTENTS: u64 = 16 << 20;

/// Elements inside a run of text, whose tags do not end a word.
const INLINE: [&str; 20] = [
  "a", "abbr", "b", "bdi", "bdo", "cite", "code", "em", "font", "i", "kbd", "mark", "q", "s",
  "small", "span", "strong", "sub", "sup", "u",
];

/// How the text of a media type is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
  Plain,
  Markup,
  /// Read by the index's [`PdfReader`], when it has one.
  Pdf,
}

/// The format of `media_type`, or `None` when its text is not indexed.
pub(crate) fn format_of(media_type: &str) -> Option<Format> {
  let essence = media_type
    .split(';')
    .next()
    .unwrap_or_default()
    .trim()
    .to_ascii_lowercase();
  match essence.as_str() {
    "text/html" | "text/xml" | "application/xhtml+xml" | "application/xml" => Some(Format::Markup),
    "application/pdf" => Some(Format::Pdf),
    other if other.starts_with("text/") => Some(Format::Plain),
    _ => None,
  }
}

/// The text of the file at `path`; empty for bytes that are not text.
pub(crate) fn text_of(path: &Path, format: Format, pdf: Option<&PdfReader>) -> io::Result<String> {
  if format == Format::Pdf {
    return pdf.map_or(Ok(String::new()), |reader| reader.text_of(path));
  }
  let mut bytes = Vec::new();
  File::open(path)?
    .take(MAX_CONTENTS)
    .read_to_end(&mut bytes)?;
  let text = decode(&bytes);
  Ok(match format {
    Format::Plain | Format::Pdf => text,
    Format::Markup => strip_markup(&text),
  })
}

/// Text in UTF-16 with a byte order mark, or in UTF-8.
fn decode(bytes: &[u8]) -> String {
  let utf16 = |bytes: &[u8], unit: fn([u8; 2]) -> u16| {
    let units: Vec<u16> = bytes
      .as_chunks::<2>()
      .0
      .iter()
      .map(|pair| unit(*pair))
      .collect();
    String::from_utf16_lossy(&units)
  };
  match bytes {
    [0xff, 0xfe, rest @ ..] => utf16(rest, u16::from_le_bytes),
    [0xfe, 0xff, rest @ ..] => utf16(rest, u16::from_be_bytes),
    _ if bytes.contains(&0) => String::new(),
    _ => String::from_utf8_lossy(bytes).into_owned(),
  }
}

/// Quotes that may stay open in a document before `>` ends a tag wherever it
/// stands. Looking for the end of each takes a pass over the rest of the text.
const OPEN_QUOTES: usize = 16;

/// The text between the tags of an HTML or XML document, without scripts,
/// styles and comments.
fn strip_markup(document: &str) -> String {
  let mut out = String::with_capacity(document.len() / 2);
  let mut rest = document;
  let mut quotes = OPEN_QUOTES;
  while let Some(at) = rest.find(['<', '&']) {
    out.push_str(&rest[..at]);
    rest = &rest[at..];
    if rest.starts_with('&') {
      let (text, length) = entity(rest);
      out.push_str(&text);
      rest = &rest[length..];
      continue;
    }
    if let Some(comment) = rest.strip_prefix("<!--") {
      rest = comment.split_once("-->").map_or("", |(_, after)| after);
      continue;
    }
    let inside = &rest[1..];
    let closing = inside.starts_with('/');
    let inside = inside.strip_prefix('/').unwrap_or(inside);
    let name: String = inside
      .chars()
      .take_while(char::is_ascii_alphanumeric)
      .map(|c| c.to_ascii_lowercase())
      .collect();
    if name.is_empty() && !closing && !inside.starts_with(['!', '?']) {
      out.push('<');
      rest = inside;
      continue;
    }
    rest = &rest[tag_length(rest, &mut quotes)..];
    if !closing && (name == "script" || name == "style") {
      rest = after_raw_text(rest, &name);
    }
    if !INLINE.contains(&name.as_str()) {
      out.push(' ');
    }
  }
  out.push_str(rest);
  out
}

/// The length of the tag that starts `text`: up to the first `>` outside
/// quotes, or the first one when a quote never ends, of which `quotes` counts
/// down how many the document may still have.
fn tag_length(text: &str, quotes: &mut usize) -> usize {
  if *quotes > 0 {
    let mut quote = None;
    for (at, c) in text.char_indices() {
      match (quote, c) {
        (None, '>') => return at + 1,
        (None, '"' | '\'') => quote = Some(c),
        (Some(open), _) if open == c => quote = None,
        _ => {}
      }
    }
    *quotes -= 1;
  }
  text.find('>').map_or(text.len(), |at| at + 1)
}

/// What follows the content of a `name` element, whose content is not text.
fn after_raw_text<'a>(text: &'a str, name: &str) -> &'a str {
  text
    .match_indices("</")
    .find(|(at, _)| {
      text
        .get(at + 2..at + 2 + name.len())
        .is_some_and(|end| end.eq_ignore_ascii_case(name))
    })
    .map_or("", |(at, _)| &text[at..])
}

/// The text of the character reference that starts `text`, and its length.
/// An accented letter gives its base letter, which the index folds it to.
fn entity(text: &str) -> (String, usize) {
  let literal = || ("&".to_string(), 1);
  let Some(end) = text.bytes().take(12).position(|b| b == b';') else {
    return literal();
  };
  let name = &text[1..end];
  let digits = name.strip_prefix('#').unwrap_or(name);
  if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_alphanumeric()) {
    return literal();
  }
  let decoded = if let Some(number) = name.strip_prefix('#') {
    let code = match number.strip_prefix(['x', 'X']) {
      Some(hex) => u32::from_str_radix(hex, 16).ok(),
      None => number.parse().ok(),
    };
    code.and_then(char::from_u32).map(String::from)
  } else {
    match name {
      "amp" => Some("&".into()),
      "lt" => Some("<".into()),
      "gt" => Some(">".into()),
      "quot" => Some("\"".into()),
      "apos" | "rsquo" | "lsquo" => Some("'".into()),
      "shy" => Some(String::new()),
      "AElig" | "aelig" => Some("ae".into()),
      "OElig" | "oelig" => Some("oe".into()),
      "szlig" => Some("ss".into()),
      _ => {
        let accent = name.get(1..).unwrap_or_default();
        let letter = matches!(
          accent,
          "acute" | "grave" | "circ" | "tilde" | "uml" | "cedil" | "ring" | "caron" | "slash"
        );
        let first = name.chars().next().filter(char::is_ascii_alphabetic);
        // Every other named character is punctuation or a symbol.
        Some(first.filter(|_| letter).map_or(" ".into(), String::from))
      }
    }
  };
  decoded.map_or_else(literal, |decoded| (decoded, end + 1))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn markup_leaves_the_words_a_reader_sees() {
    let page = "<!DOCTYPE html><title>Ki&ecirc;̀u</title><STYLE>p { color: red }</STYLE>\
      <!-- hidden <p> --><p title=\"a > b\">Tr<b>ă</b>m n&#x103;m</p><p>trong</p>\
      <script>if (1 < 2) { \"</p>\" }</Script>1 < 2 &amp; AT&T";
    let words: Vec<String> = strip_markup(page)
      .split_whitespace()
      .map(String::from)
      .collect();
    assert_eq!(words.join(" "), "Kie\u{300}u Trăm năm trong 1 < 2 & AT&T");
    // Many quotes that never end cost one pass each at most a few times.
    let hostile = "<a \">\" ".repeat(200_000);
    let began = std::time::Instant::now();
    strip_markup(&hostile);
    assert!(began.elapsed() < std::time::Duration::from_secs(5));
    // Text cut inside a tag, a comment or a reference ends there.
    assert_eq!(strip_markup("a <b title=\"x"), "a ");
    assert_eq!(strip_markup("a <!-- b"), "a ");
    assert_eq!(strip_markup("é&é; b"), "é&é; b");
  }
}
