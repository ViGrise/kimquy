//! Writes XML. Text and attributes come from publishers, so every one is
//! escaped, and what XML has no place for is left out.

/// A document that grows from its start to its end.
pub(super) struct Xml {
  text: String,
  open: Vec<&'static str>,
}

type Attributes<'a> = &'a [(&'a str, &'a str)];

impl Xml {
  pub(super) fn new() -> Self {
    Self {
      text: "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n".into(),
      open: Vec::new(),
    }
  }

  fn escaped(&mut self, text: &str) {
    for c in text.chars() {
      match c {
        '&' => self.text.push_str("&amp;"),
        '<' => self.text.push_str("&lt;"),
        '>' => self.text.push_str("&gt;"),
        '"' => self.text.push_str("&quot;"),
        '\t' | '\n' | '\r' => self.text.push(c),
        // Control characters and these two are no characters of XML 1.0.
        '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {}
        _ => self.text.push(c),
      }
    }
  }

  fn tag(&mut self, name: &str, attributes: Attributes<'_>) {
    self.text.push('<');
    self.text.push_str(name);
    for (key, value) in attributes {
      self.text.push(' ');
      self.text.push_str(key);
      self.text.push_str("=\"");
      self.escaped(value);
      self.text.push('"');
    }
  }

  /// Begins an element that others go in.
  pub(super) fn begin(&mut self, name: &'static str, attributes: Attributes<'_>) {
    self.tag(name, attributes);
    self.text.push('>');
    self.open.push(name);
  }

  /// Ends the element that began last.
  pub(super) fn end(&mut self) {
    if let Some(name) = self.open.pop() {
      self.text.push_str("</");
      self.text.push_str(name);
      self.text.push_str(">\n");
    }
  }

  /// An element without content.
  pub(super) fn empty(&mut self, name: &str, attributes: Attributes<'_>) {
    self.tag(name, attributes);
    self.text.push_str("/>\n");
  }

  /// An element with text.
  pub(super) fn element(&mut self, name: &'static str, attributes: Attributes<'_>, text: &str) {
    self.begin(name, attributes);
    self.escaped(text);
    self.end();
  }

  /// The document, with every element ended.
  pub(super) fn finish(mut self) -> String {
    while !self.open.is_empty() {
      self.end();
    }
    self.text
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn text_of_publishers_never_becomes_markup() {
    let mut xml = Xml::new();
    xml.begin("a", &[("b", "\"><x y=\"")]);
    xml.element("c", &[], "<script>&\u{0}\u{b}ễ\u{ffff}");
    xml.empty("d", &[]);
    assert_eq!(
      xml.finish().lines().skip(1).collect::<String>(),
      "<a b=\"&quot;&gt;&lt;x y=&quot;\"><c>&lt;script&gt;&amp;ễ</c><d/></a>"
    );
  }
}
