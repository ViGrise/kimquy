//! The license field every record carries.

use ciborium::Value;
use kimquy_content::cbor::{Fields, MapBuilder, as_text};

use crate::{CatalogError, check_count, check_len, ensure};

const MAX_LICENSE_ID: usize = 256;
const MAX_BASIS: usize = 1024;
const MAX_ATTRIBUTION: usize = 2048;
const MAX_JURISDICTIONS: usize = 300;

const PUBLIC_DOMAIN: &str = "public-domain";
const OWN_WORK: &str = "LicenseRef-own-work";
const UNKNOWN: &str = "unknown";

/// License of a catalog record. Always present on every record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum License {
  /// An SPDX license expression, such as `CC-BY-4.0` or `CC0-1.0`.
  Spdx(String),
  /// Public domain, with the basis for that claim and where it holds, because
  /// public domain differs between countries.
  PublicDomain {
    /// Why the work is in the public domain, e.g. "author died 1940".
    basis: String,
    /// Where the claim holds.
    jurisdictions: Jurisdictions,
  },
  /// The publisher's own work, not yet under an open license.
  OwnWork,
  /// License not known.
  Unknown,
}

/// Where a public-domain claim holds: everywhere, or a non-empty list of
/// ISO 3166-1 alpha-2 country codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Jurisdictions(Option<Vec<String>>);

impl Jurisdictions {
  /// The claim holds in every country.
  pub fn everywhere() -> Self {
    Self(None)
  }

  /// The claim holds in the listed countries. Returns `None` for an empty
  /// list or a code that is not two uppercase ASCII letters.
  pub fn countries(codes: Vec<String>) -> Option<Self> {
    let valid = |code: &String| code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase());
    (!codes.is_empty() && codes.iter().all(valid)).then_some(Self(Some(codes)))
  }

  /// The listed country codes, or `None` when the claim holds everywhere.
  pub fn codes(&self) -> Option<&[String]> {
    self.0.as_deref()
  }
}

impl License {
  /// Whether other nodes replicate this content by default (runtime invariant 3).
  ///
  /// `OwnWork` and `Unknown` stay on the publisher's node unless another
  /// node's operator opts in, and so does an expression with a word that
  /// says as much, such as `Unknown` or `NOASSERTION`.
  pub fn auto_replicates_by_default(&self) -> bool {
    match self {
      License::Spdx(id) => !id.split([' ', '(', ')']).any(is_reserved),
      License::PublicDomain { .. } => true,
      License::OwnWork | License::Unknown => false,
    }
  }

  /// The identifier used on the wire and in config files.
  pub fn id(&self) -> &str {
    match self {
      License::Spdx(id) => id,
      License::PublicDomain { .. } => PUBLIC_DOMAIN,
      License::OwnWork => OWN_WORK,
      License::Unknown => UNKNOWN,
    }
  }

  /// Encodes the license with the optional credit text that licenses such as
  /// CC BY require.
  pub fn encode(&self, attribution: Option<&str>) -> Result<Value, CatalogError> {
    self.check()?;
    if let Some(text) = attribution {
      check_len(text, MAX_ATTRIBUTION, "license attribution")?;
    }
    let mut map = MapBuilder::new().text("id", self.id());
    if let License::PublicDomain {
      basis,
      jurisdictions,
    } = self
    {
      let codes = match jurisdictions.codes() {
        None => vec![Value::Text("*".into())],
        Some(codes) => codes.iter().map(|c| Value::Text(c.clone())).collect(),
      };
      map = map
        .text("basis", basis)
        .value("jurisdictions", Value::Array(codes));
    }
    Ok(
      map
        .opt("attribution", attribution.map(|a| Value::Text(a.into())))
        .build(),
    )
  }

  /// Decodes a license and its attribution.
  pub fn decode(value: Value) -> Result<(Self, Option<String>), CatalogError> {
    let mut fields = Fields::new(value)?;
    let id = fields.text("id")?;
    let license = match id.as_str() {
      PUBLIC_DOMAIN => {
        let basis = fields.text("basis")?;
        let codes = fields
          .array("jurisdictions")?
          .into_iter()
          .map(|v| as_text(v, "jurisdiction"))
          .collect::<Result<Vec<_>, _>>()?;
        let jurisdictions = if codes == ["*"] {
          Jurisdictions::everywhere()
        } else {
          check_count(&codes, MAX_JURISDICTIONS, "jurisdictions")?;
          Jurisdictions::countries(codes).ok_or_else(|| {
            CatalogError::Invalid("jurisdictions must be `*` or ISO 3166 country codes".into())
          })?
        };
        License::PublicDomain {
          basis,
          jurisdictions,
        }
      }
      OWN_WORK => License::OwnWork,
      UNKNOWN => License::Unknown,
      _ => License::Spdx(id),
    };
    let attribution = fields.text_opt("attribution")?;
    // The license map is closed: what a node may replicate must not depend on keys it ignores.
    let extensions = fields.finish()?;
    ensure(extensions.is_empty(), || {
      "the license map takes no extension keys".into()
    })?;
    license.encode(attribution.as_deref())?;
    Ok((license, attribution))
  }

  fn check(&self) -> Result<(), CatalogError> {
    match self {
      License::Spdx(id) => {
        check_len(id, MAX_LICENSE_ID, "license id")?;
        let allowed = |b: u8| b.is_ascii_alphanumeric() || b"-.+:() ".contains(&b);
        ensure(!id.trim().is_empty() && id.bytes().all(allowed), || {
          format!("license id {id:?} is not an SPDX expression")
        })?;
        ensure(
          ![PUBLIC_DOMAIN, OWN_WORK, UNKNOWN].contains(&id.as_str()),
          || format!("license id {id} has its own license kind"),
        )
      }
      License::PublicDomain {
        basis,
        jurisdictions,
      } => {
        check_len(basis, MAX_BASIS, "public-domain basis")?;
        ensure(!basis.trim().is_empty(), || {
          "a public-domain license needs a basis".into()
        })?;
        check_count(
          jurisdictions.codes().unwrap_or_default(),
          MAX_JURISDICTIONS,
          "jurisdictions",
        )
      }
      License::OwnWork | License::Unknown => Ok(()),
    }
  }
}

/// Whether `word` of a license expression names no license others may rely
/// on: a word for a license kind of its own in any case, or one by which SPDX
/// says that nothing is known.
fn is_reserved(word: &str) -> bool {
  [PUBLIC_DOMAIN, OWN_WORK, UNKNOWN, "NONE", "NOASSERTION"]
    .iter()
    .any(|reserved| word.eq_ignore_ascii_case(reserved))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_open_licenses_auto_replicate() {
    assert!(License::Spdx("CC0-1.0".into()).auto_replicates_by_default());
    assert!(
      License::PublicDomain {
        basis: "published before 1929".into(),
        jurisdictions: Jurisdictions::everywhere(),
      }
      .auto_replicates_by_default()
    );
    assert!(!License::OwnWork.auto_replicates_by_default());
    assert!(!License::Unknown.auto_replicates_by_default());
    for misspelled in [
      "Unknown",
      " unknown",
      "licenseref-own-work",
      "MIT OR UNKNOWN",
    ] {
      let license = License::Spdx(misspelled.into());
      assert!(!license.auto_replicates_by_default(), "{misspelled}");
    }
  }

  #[test]
  fn public_domain_claims_must_name_why_and_where_they_hold() -> Result<(), CatalogError> {
    assert!(Jurisdictions::countries(vec![]).is_none());
    assert!(Jurisdictions::countries(vec!["usa".into()]).is_none());

    let no_basis = License::PublicDomain {
      basis: " ".into(),
      jurisdictions: Jurisdictions::everywhere(),
    };
    assert!(no_basis.encode(None).is_err());

    let missing_jurisdictions = MapBuilder::new()
      .text("id", "public-domain")
      .text("basis", "author died 1900")
      .build();
    assert!(License::decode(missing_jurisdictions).is_err());

    let us = License::PublicDomain {
      basis: "published before 1929".into(),
      jurisdictions: Jurisdictions::countries(vec!["US".into()])
        .ok_or_else(|| CatalogError::Invalid("US".into()))?,
    };
    assert_eq!(
      License::decode(us.encode(Some("Project Gutenberg"))?)?.0,
      us
    );
    Ok(())
  }

  #[test]
  fn reserved_ids_cannot_pose_as_spdx_expressions() {
    for id in [
      "public-domain",
      "unknown",
      "LicenseRef-own-work",
      "",
      "CC BY\n",
    ] {
      assert!(License::Spdx(id.into()).encode(None).is_err(), "{id:?}");
    }
  }
}
