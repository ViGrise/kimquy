//! Reading a license and an external source from the text an operator or
//! publisher writes, in a command or a file.

use kimquy_catalog::{Jurisdictions, License, SourceRef};
use kimquy_sources::{HttpSource, Origin, SourceError, Stated, Statement};

use crate::{NodeConfig, NodeError};

/// A license from its id: an SPDX expression, `public-domain` with a basis
/// and the jurisdictions where the claim holds (`*` for everywhere),
/// `LicenseRef-own-work` or `unknown`.
pub fn parse_license(
  id: &str,
  basis: Option<String>,
  jurisdictions: Vec<String>,
) -> Result<License, NodeError> {
  let refused = |message: &str| NodeError::Refused(message.into());
  let id = id.trim();
  // A reserved word in other letters would read as an SPDX license, and
  // other nodes would copy a work whose license nobody knows.
  let reserved = ["public-domain", "LicenseRef-own-work", "unknown"]
    .into_iter()
    .find(|word| word.eq_ignore_ascii_case(id));
  Ok(match reserved.unwrap_or(id) {
    "public-domain" => {
      let basis = basis.ok_or_else(|| refused("a public-domain license needs a basis"))?;
      let jurisdictions = if jurisdictions.is_empty() {
        return Err(refused(
          "a public-domain license needs jurisdictions: country codes, or * for everywhere",
        ));
      } else if jurisdictions == ["*"] {
        Jurisdictions::everywhere()
      } else {
        Jurisdictions::countries(jurisdictions)
          .ok_or_else(|| refused("jurisdictions are ISO 3166 codes such as US or VN"))?
      };
      License::PublicDomain {
        basis,
        jurisdictions,
      }
    }
    "LicenseRef-own-work" => License::OwnWork,
    "unknown" => License::Unknown,
    spdx => License::Spdx(spdx.into()),
  })
}

/// What the archive in `origin`, such as `arxiv:2101.00027`, says about a
/// work, with the license it states. The archive sees the request, so a
/// relay-only node asks through `sources.http.proxy` or not at all.
pub fn license_from(origin: &str, config: &NodeConfig) -> Result<(License, Statement), NodeError> {
  let refused = |message: String| NodeError::Refused(message);
  let origin: Origin = origin.parse().map_err(|_| {
    refused(format!(
      "{origin}: expected arxiv:<id>, gutenberg:<number> or commons:<file name>"
    ))
  })?;
  let http = match config.http_proxy()? {
    Some(proxy) => HttpSource::through(&proxy).map_err(|e| refused(e.to_string()))?,
    None if config.relay_only()? => {
      return Err(refused(
        "asking the archive would show this node's address; set sources.http.proxy or give --license"
          .into(),
      ));
    }
    None => HttpSource::new(),
  };
  let statement = origin.statement(&http).map_err(|e| {
    let reason = match e {
      SourceError::Unavailable(reason) => reason,
      other => other.to_string(),
    };
    refused(format!(
      "{reason}; check the license yourself and give --license"
    ))
  })?;
  let license = match &statement.license {
    Stated::Spdx(id) => parse_license(id, None, vec![])?,
    Stated::PublicDomain { basis, country } => parse_license(
      "public-domain",
      Some(basis.clone()),
      vec![(*country).into()],
    )?,
  };
  Ok((license, statement))
}

/// An external source written as `scheme=identifier`, such as
/// `http=https://example.org/book.epub`.
pub fn parse_source(text: &str) -> Result<SourceRef, NodeError> {
  let (scheme, id) = text
    .split_once('=')
    .ok_or_else(|| NodeError::Refused(format!("source {text}: expected scheme=identifier")))?;
  Ok(SourceRef {
    scheme: scheme.into(),
    id: id.into(),
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_reserved_word_in_any_letters_keeps_its_meaning() -> Result<(), NodeError> {
    let parsed = |id: &str| parse_license(id, None, vec![]);
    assert_eq!(parsed("Unknown")?, License::Unknown);
    assert_eq!(parsed(" licenseref-OWN-work ")?, License::OwnWork);
    assert!(parsed("Public-Domain").is_err(), "it needs a basis");
    assert_eq!(parsed("CC0-1.0")?, License::Spdx("CC0-1.0".into()));
    Ok(())
  }
}
