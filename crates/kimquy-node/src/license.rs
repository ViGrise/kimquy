//! Reading a license and an external source from the text an operator or
//! publisher writes, in a command or a file.

use kimquy_catalog::{Jurisdictions, License, SourceRef};

use crate::NodeError;

/// A license from its id: an SPDX expression, `public-domain` with a basis
/// and the jurisdictions where the claim holds (`*` for everywhere),
/// `LicenseRef-own-work` or `unknown`.
pub fn parse_license(
  id: &str,
  basis: Option<String>,
  jurisdictions: Vec<String>,
) -> Result<License, NodeError> {
  let refused = |message: &str| NodeError::Refused(message.into());
  Ok(match id {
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
