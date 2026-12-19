//! Where a work comes from: what arXiv, Project Gutenberg and Wikimedia
//! Commons say about its license. Only statements that name a license are
//! taken. Anything else is an error that tells the publisher what to check,
//! because a wrong license in a signed record spreads with the file.

use std::fmt;
use std::str::FromStr;

use crate::{HttpSource, SourceError};

/// Most bytes read of an answer.
const MAX_ANSWER: u64 = 4 << 20;

/// Authors named in a credit line before the rest become "et al.".
const AUTHORS_NAMED: usize = 10;

/// Longest credit line, in characters.
const MAX_CREDIT: usize = 500;

/// A work at one of the archives whose license statements Kimquy reads,
/// written as `arxiv:2101.00027`, `gutenberg:1342` or
/// `commons:File:Example.jpg`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
  /// An arXiv identifier, without a version.
  Arxiv(String),
  /// A Project Gutenberg book number.
  Gutenberg(u64),
  /// A file name on Wikimedia Commons, without `File:`.
  Commons(String),
}

/// What an archive says about a work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
  /// The license it names.
  pub license: Stated,
  /// The work's title.
  pub title: Option<String>,
  /// Credit for licenses that require one.
  pub credit: Option<String>,
}

/// A license an archive states.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stated {
  /// An SPDX license id.
  Spdx(String),
  /// In the public domain of one country, on the archive's word.
  PublicDomain {
    /// What the archive says.
    basis: String,
    /// The ISO 3166-1 alpha-2 code of the country.
    country: &'static str,
  },
}

fn refused(message: impl fmt::Display) -> SourceError {
  SourceError::Unavailable(message.to_string())
}

impl FromStr for Origin {
  type Err = SourceError;

  fn from_str(text: &str) -> Result<Self, SourceError> {
    let unknown = || SourceError::Identifier(text.into());
    let (archive, id) = text.split_once(':').ok_or_else(unknown)?;
    let id = id.trim();
    match archive {
      "arxiv" => {
        let id = match id.rsplit_once('v') {
          Some((id, version)) if version.parse::<u32>().is_ok() => id,
          _ => id,
        };
        let allowed = |b: u8| b.is_ascii_alphanumeric() || b"./-".contains(&b);
        let valid = id.bytes().all(allowed) && id.bytes().any(|b| b.is_ascii_digit());
        valid.then(|| Self::Arxiv(id.into())).ok_or_else(unknown)
      }
      "gutenberg" => id.parse().map(Self::Gutenberg).map_err(|_| unknown()),
      "commons" => {
        let name = id.strip_prefix("File:").unwrap_or(id).trim();
        let valid = !name.is_empty() && !name.contains(['|', '#', '<', '>', '[', ']']);
        valid
          .then(|| Self::Commons(name.into()))
          .ok_or_else(unknown)
      }
      _ => Err(unknown()),
    }
  }
}

impl Origin {
  fn url(&self) -> String {
    match self {
      Self::Arxiv(id) => format!(
        "https://export.arxiv.org/oai2?verb=GetRecord&metadataPrefix=arXiv&identifier=oai:arXiv.org:{id}"
      ),
      Self::Gutenberg(number) => {
        format!("https://www.gutenberg.org/cache/epub/{number}/pg{number}.rdf")
      }
      Self::Commons(name) => format!(
        "https://commons.wikimedia.org/w/api.php?action=query&format=json&formatversion=2&prop=imageinfo&iiprop=extmetadata&titles=File:{}",
        percent_encoded(name)
      ),
    }
  }

  /// Asks the archive over HTTPS what it says about the work.
  pub fn statement(&self, http: &HttpSource) -> Result<Statement, SourceError> {
    self.parse(&http.text(&self.url(), MAX_ANSWER)?)
  }

  /// Reads the archive's answer.
  fn parse(&self, answer: &str) -> Result<Statement, SourceError> {
    match self {
      Self::Arxiv(id) => {
        let license = element(answer, "license")
          .ok_or_else(|| refused(format!("arXiv states no license for {id}")))?;
        let authors: Vec<String> = elements(answer, "author")
          .filter_map(|author| {
            let names = [element(author, "forenames"), element(author, "keyname")];
            let name = names.into_iter().flatten().collect::<Vec<_>>().join(" ");
            (!name.is_empty()).then_some(name)
          })
          .collect();
        let mut credit = authors[..authors.len().min(AUTHORS_NAMED)].join(", ");
        if authors.len() > AUTHORS_NAMED {
          credit.push_str(" et al.");
        }
        Ok(Statement {
          license: Stated::Spdx(spdx_of(&license)?),
          title: element(answer, "title"),
          credit: Some(shortened(&format!("{credit}, arXiv:{id}"))),
        })
      }
      Self::Gutenberg(number) => {
        let rights = element(answer, "dcterms:rights")
          .ok_or_else(|| refused(format!("Project Gutenberg states no rights for {number}")))?;
        if rights != "Public domain in the USA." {
          return Err(refused(format!(
            "Project Gutenberg says of {number}: {rights}"
          )));
        }
        Ok(Statement {
          license: Stated::PublicDomain {
            basis: format!("Project Gutenberg {number}: {rights}"),
            country: "US",
          },
          title: element(answer, "dcterms:title"),
          credit: None,
        })
      }
      Self::Commons(name) => {
        let answer: serde_json::Value = serde_json::from_str(answer)
          .map_err(|e| refused(format!("Wikimedia Commons sent no JSON: {e}")))?;
        let about = &answer["query"]["pages"][0]["imageinfo"][0]["extmetadata"];
        if !about.is_object() {
          return Err(refused(format!("Wikimedia Commons has no file {name}")));
        }
        let field = |key: &str| {
          let text = plain(about[key]["value"].as_str()?);
          (!text.is_empty()).then_some(text)
        };
        let Some(license) = field("LicenseUrl") else {
          let says = field("UsageTerms").unwrap_or_else(|| "nothing".into());
          return Err(refused(format!(
            "Wikimedia Commons names no license for {name}; it says: {says}"
          )));
        };
        let author = field("Attribution").or_else(|| field("Artist"));
        Ok(Statement {
          license: Stated::Spdx(spdx_of(&license)?),
          title: Some(name.clone()),
          credit: author.map(|a| shortened(&format!("{a}, via Wikimedia Commons"))),
        })
      }
    }
  }
}

/// The SPDX id of a Creative Commons license named by its URL. Versions
/// ported to one country have ids of their own for a few countries only, so
/// they are left to the publisher.
fn spdx_of(url: &str) -> Result<String, SourceError> {
  let unknown = || refused(format!("{url} is not a license Kimquy can name by itself"));
  let path = url
    .trim()
    .trim_start_matches("http://")
    .trim_start_matches("https://")
    .trim_start_matches("www.")
    .strip_prefix("creativecommons.org/")
    .ok_or_else(unknown)?;
  let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
  match parts[..] {
    ["publicdomain", "zero", "1.0"] => Ok("CC0-1.0".into()),
    ["licenses", kind, version]
      if ["by", "by-sa", "by-nd", "by-nc", "by-nc-sa", "by-nc-nd"].contains(&kind)
        && ["1.0", "2.0", "2.5", "3.0", "4.0"].contains(&version) =>
    {
      Ok(format!("CC-{}-{version}", kind.to_uppercase()))
    }
    _ => Err(unknown()),
  }
}

/// The contents of every `<name>` element of `xml`, without attributes.
fn elements<'a>(xml: &'a str, name: &str) -> impl Iterator<Item = &'a str> {
  let (open, close) = (format!("<{name}>"), format!("</{name}>"));
  let mut rest = xml;
  std::iter::from_fn(move || {
    let start = rest.find(&open)? + open.len();
    let end = start + rest[start..].find(&close)?;
    let inner = &rest[start..end];
    rest = &rest[end + close.len()..];
    Some(inner)
  })
}

/// The text of the first `<name>` element of `xml`.
fn element(xml: &str, name: &str) -> Option<String> {
  let text = plain(elements(xml, name).next()?);
  (!text.is_empty()).then_some(text)
}

/// Text without markup: tags dropped, the usual entities read, and white
/// space collapsed.
fn plain(markup: &str) -> String {
  let mut text = String::new();
  let mut rest = markup;
  while let Some(start) = rest.find('<') {
    text.push_str(&rest[..start]);
    rest = rest[start..]
      .find('>')
      .map_or("", |end| &rest[start + end + 1..]);
  }
  text.push_str(rest);
  // The ampersand comes last, so an escaped entity stays text.
  for (entity, character) in [
    ("&lt;", "<"),
    ("&gt;", ">"),
    ("&quot;", "\""),
    ("&apos;", "'"),
    ("&#39;", "'"),
    ("&#039;", "'"),
    ("&nbsp;", " "),
    ("&amp;", "&"),
  ] {
    text = text.replace(entity, character);
  }
  text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn shortened(text: &str) -> String {
  if text.chars().count() <= MAX_CREDIT {
    return text.into();
  }
  text.chars().take(MAX_CREDIT - 1).chain(['…']).collect()
}

fn percent_encoded(text: &str) -> String {
  text
    .bytes()
    .map(|b| {
      if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
        char::from(b).to_string()
      } else {
        format!("%{b:02X}")
      }
    })
    .collect()
}

#[cfg(test)]
mod tests {
  use super::*;

  // The parts of each archive's answer that are read, in the shape it sends.
  const ARXIV: &str = "<metadata>\n <arXiv xmlns=\"http://arxiv.org/OAI/arXiv/\">\n <id>2101.00027</id>\n <authors>\n <author>\n <keyname>Gao</keyname>\n <forenames>Leo</forenames>\n </author>\n <author><keyname>Biderman</keyname><forenames>Stella</forenames></author>\n </authors>\n <title>The Pile: Text &amp; More</title>\n <license>http://creativecommons.org/licenses/by/4.0/</license>\n";
  const GUTENBERG: &str = "<pgterms:ebook rdf:about=\"ebooks/1342\">\n <dcterms:license rdf:resource=\"license\"/>\n <dcterms:rights>Public domain in the USA.</dcterms:rights>\n <dcterms:title>Pride and Prejudice</dcterms:title>\n</pgterms:ebook>\n<cc:Work rdf:about=\"\">\n <cc:license rdf:resource=\"https://creativecommons.org/publicdomain/zero/1.0/\"/>";
  const COMMONS: &str = r#"{"query":{"pages":[{"title":"File:Cat.jpg","imageinfo":[{"extmetadata":{"Artist":{"value":"<a href=\"//commons.wikimedia.org/wiki/User:A\">A. Photographer</a>"},"LicenseUrl":{"value":"https://creativecommons.org/licenses/by-sa/3.0"}}}]}]}}"#;

  fn origin(text: &str) -> Result<Origin, SourceError> {
    text.parse()
  }

  #[test]
  fn each_archive_s_statement_becomes_a_license() -> Result<(), SourceError> {
    let paper = origin("arxiv:2101.00027v2")?.parse(ARXIV)?;
    assert_eq!(paper.license, Stated::Spdx("CC-BY-4.0".into()));
    assert_eq!(paper.title.as_deref(), Some("The Pile: Text & More"));
    let credit = "Leo Gao, Stella Biderman, arXiv:2101.00027";
    assert_eq!(paper.credit.as_deref(), Some(credit));

    // The CC0 in the answer covers Gutenberg's metadata, not the book.
    let book = origin("gutenberg:1342")?.parse(GUTENBERG)?;
    assert_eq!(
      book.license,
      Stated::PublicDomain {
        basis: "Project Gutenberg 1342: Public domain in the USA.".into(),
        country: "US"
      }
    );

    let picture = origin("commons:File:Cat.jpg")?.parse(COMMONS)?;
    assert_eq!(picture.license, Stated::Spdx("CC-BY-SA-3.0".into()));
    let credit = "A. Photographer, via Wikimedia Commons";
    assert_eq!(picture.credit.as_deref(), Some(credit));
    Ok(())
  }

  #[test]
  fn a_statement_that_names_no_open_license_is_refused() -> Result<(), SourceError> {
    let arxiv_only = ARXIV.replace(
      "http://creativecommons.org/licenses/by/4.0/",
      "http://arxiv.org/licenses/nonexclusive-distrib/1.0/",
    );
    assert!(origin("arxiv:1706.03762")?.parse(&arxiv_only).is_err());
    assert!(origin("arxiv:9999.99999")?.parse("<error/>").is_err());
    let copyrighted = GUTENBERG.replace("Public domain in the USA.", "Copyrighted.");
    assert!(origin("gutenberg:1")?.parse(&copyrighted).is_err());
    // Commons marks old paintings as public domain without saying where.
    let marked = COMMONS.replace("LicenseUrl", "UsageTerms");
    assert!(origin("commons:Cat.jpg")?.parse(&marked).is_err());
    let ported = COMMONS.replace("by-sa/3.0", "by-sa/3.0/de");
    assert!(origin("commons:Cat.jpg")?.parse(&ported).is_err());
    for bad in [
      "1342",
      "doi:10.1/x",
      "gutenberg:x",
      "arxiv:a&b=1",
      "commons:",
    ] {
      assert!(origin(bad).is_err(), "{bad}");
    }
    Ok(())
  }
}
