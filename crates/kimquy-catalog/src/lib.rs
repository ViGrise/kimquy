//! Catalogs for Kimquy.
//!
//! A catalog is a header signed by its owner key and one branch per signer
//! key, each with Merkle search trees of records and tombstones keyed by
//! ContentID; subscribers see the merged view. It is named by a CatalogID that
//! survives key rotation. Every record carries a [`License`]; the field is never optional.
//! See `docs/design.md`, section 7, and the rules in `CLAUDE.md`.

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
  /// Whether other nodes replicate this content by default (design rule 3).
  ///
  /// `OwnWork` and `Unknown` stay on the publisher's node unless another
  /// node's operator opts in.
  pub fn auto_replicates_by_default(&self) -> bool {
    matches!(self, License::Spdx(_) | License::PublicDomain { .. })
  }

  /// The identifier used on the wire and in config files.
  pub fn id(&self) -> &str {
    match self {
      License::Spdx(id) => id,
      License::PublicDomain { .. } => "public-domain",
      License::OwnWork => "LicenseRef-own-work",
      License::Unknown => "unknown",
    }
  }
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
  }

  #[test]
  fn public_domain_claims_must_name_where_they_hold() {
    assert!(Jurisdictions::countries(vec![]).is_none());
    assert!(Jurisdictions::countries(vec!["usa".into()]).is_none());
    let us = Jurisdictions::countries(vec!["US".into()]);
    assert_eq!(
      us.as_ref().and_then(Jurisdictions::codes),
      Some(&["US".to_string()][..])
    );
  }
}
