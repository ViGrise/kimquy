//! The signed catalog header and the helpers its readers share.

mod owner;

pub use owner::{Genesis, OwnerRequest, Reset, Successor};

use ciborium::Value;
use kimquy_content::cbor::{Fields, MapBuilder, as_text, canonical_bytes, decode_canonical};

use crate::keys::{SIGNATURE_LEN, sign};
use crate::{
  CATALOG_FORMAT, CatalogError, CatalogId, KeyId, PublicKey, PublisherParams, SigningKey,
};
use crate::{check_count, check_len, ensure};

const HEADER_DOMAIN: &str = "kimquy-catalog-header-v2";
const MAX_HEADER: usize = 256 * 1024;
const MAX_NAME: usize = 256;
const MAX_DESCRIPTION: usize = 16 * 1024;
const MAX_HOMEPAGE: usize = 2048;
const MAX_CONTACT: usize = 512;
const MAX_LANGUAGES: usize = 32;
const MAX_LANGUAGE: usize = 35;
// A catalog head holds one branch root for each signer and each revoked signer
// whose content stays, about 5.6 KiB each, and all of them must fit in it.
const MAX_SIGNERS: usize = 64;
const MAX_LABEL: usize = 256;
const MAX_REVOKED: usize = 64;

/// What a catalog lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogKind {
  /// Files.
  Content,
  /// Other catalogs.
  Directory,
  /// ContentIDs its followers refuse to store or serve.
  Blocklist,
}

impl CatalogKind {
  /// The kind's name on the wire and in commands.
  pub fn name(self) -> &'static str {
    match self {
      Self::Content => "content",
      Self::Directory => "directory",
      Self::Blocklist => "blocklist",
    }
  }

  /// The kind with name `name`.
  pub fn from_name(name: &str) -> Result<Self, CatalogError> {
    [Self::Content, Self::Directory, Self::Blocklist]
      .into_iter()
      .find(|kind| kind.name() == name)
      .ok_or_else(|| CatalogError::Invalid(format!("unknown catalog kind {name}")))
  }
}

impl std::str::FromStr for CatalogKind {
  type Err = CatalogError;

  fn from_str(name: &str) -> Result<Self, CatalogError> {
    Self::from_name(name)
  }
}

/// A key allowed to publish a branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signer {
  /// The signer's key.
  pub key: KeyId,
  /// Who holds the key, such as a machine or a team.
  pub label: String,
}

/// A former signer and the last branch version whose content stays valid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revoked {
  /// The former signer's key.
  pub key: KeyId,
  /// Branch versions after this one are ignored.
  pub last_seq: u64,
}

/// A catalog header, signed by the owner key.
#[derive(Debug, Clone, PartialEq)]
pub struct Header {
  /// The catalog.
  pub catalog: CatalogId,
  /// The owner key that signs this header.
  pub owner: PublicKey,
  /// Header version; a node keeps the highest that verifies.
  pub seq: u64,
  /// When the header was signed, in seconds since the Unix epoch.
  pub time: u64,
  /// What the catalog lists.
  pub kind: CatalogKind,
  /// Name shown to people who browse or subscribe.
  pub name: String,
  /// Description shown to people who browse or subscribe.
  pub description: Option<String>,
  /// Home page of the publisher.
  pub homepage: Option<String>,
  /// Address for copyright complaints.
  pub contact: String,
  /// Main languages of the content, as BCP 47 tags.
  pub languages: Vec<String>,
  /// Keys allowed to publish branches.
  pub signers: Vec<Signer>,
  /// Former signers.
  pub revoked: Vec<Revoked>,
  /// Publisher parameters for every file that does not override them.
  pub defaults: PublisherParams,
  /// The next owner key, in the last header of a retiring owner key.
  pub successor: Option<Successor>,
  /// `x-` extension keys, kept as decoded.
  pub extensions: Vec<(String, Value)>,
  signature: Vec<u8>,
}

impl Header {
  /// An unsigned header with no description, signers or defaults.
  pub fn new(catalog: CatalogId, seq: u64, time: u64, name: &str, contact: &str) -> Self {
    Self {
      catalog,
      owner: PublicKey::unset(),
      seq,
      time,
      kind: CatalogKind::Content,
      name: name.into(),
      description: None,
      homepage: None,
      contact: contact.into(),
      languages: Vec::new(),
      signers: Vec::new(),
      revoked: Vec::new(),
      defaults: PublisherParams::default(),
      successor: None,
      extensions: Vec::new(),
      signature: Vec::new(),
    }
  }

  /// Sets the owner field to `owner`'s key and signs the header.
  pub fn sign(mut self, owner: &SigningKey) -> Result<Self, CatalogError> {
    self.owner = PublicKey::of(owner);
    self.signature = sign(owner, HEADER_DOMAIN, self.unsigned()?.build())?;
    Ok(self)
  }

  /// Checks the signature against the header's owner field. Whether that
  /// key owns the catalog is checked by [`crate::HeaderChain`].
  pub fn verify_signature(&self) -> Result<(), CatalogError> {
    self
      .owner
      .verify(HEADER_DOMAIN, self.unsigned()?.build(), &self.signature)
  }

  /// Encodes the signed header.
  pub fn encode(&self) -> Result<Vec<u8>, CatalogError> {
    ensure(self.signature.len() == SIGNATURE_LEN, || {
      "the header is not signed".into()
    })?;
    let bytes = canonical_bytes(self.unsigned()?.bytes("signature", &self.signature).build())?;
    ensure(bytes.len() <= MAX_HEADER, || {
      format!("header is larger than {MAX_HEADER} bytes")
    })?;
    Ok(bytes)
  }

  /// Decodes a signed header and checks its limits; see [`Header::verify_signature`].
  pub fn decode(bytes: &[u8]) -> Result<Self, CatalogError> {
    ensure(bytes.len() <= MAX_HEADER, || {
      format!("header is larger than {MAX_HEADER} bytes")
    })?;
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    check_format(&mut fields)?;
    let catalog = CatalogId(fields.hash("catalog")?);
    let owner = PublicKey::take(&mut fields, "owner")?;
    let seq = fields.uint("seq")?;
    let time = fields.uint("time")?;
    let kind = fields
      .text_opt("kind")?
      .map_or(Ok(CatalogKind::Content), |name| {
        CatalogKind::from_name(&name)
      })?;
    let name = fields.text("name")?;
    let description = fields.text_opt("description")?;
    let homepage = fields.text_opt("homepage")?;
    let contact = fields.text("contact")?;
    let languages = fields
      .array_opt("languages")?
      .unwrap_or_default()
      .into_iter()
      .map(|v| as_text(v, "language"))
      .collect::<Result<_, _>>()?;
    let signers = fields
      .array_opt("signers")?
      .unwrap_or_default()
      .into_iter()
      .map(|value| {
        let mut signer = Fields::new(value)?;
        let entry = Signer {
          key: KeyId(signer.hash("key")?),
          label: signer.text("label")?,
        };
        closed(signer, "signer")?;
        Ok(entry)
      })
      .collect::<Result<_, CatalogError>>()?;
    let revoked = fields
      .array_opt("revoked")?
      .unwrap_or_default()
      .into_iter()
      .map(|value| {
        let mut revoked = Fields::new(value)?;
        let entry = Revoked {
          key: KeyId(revoked.hash("key")?),
          last_seq: revoked.uint("last_seq")?,
        };
        closed(revoked, "revoked signer")?;
        Ok(entry)
      })
      .collect::<Result<_, CatalogError>>()?;
    let defaults = fields
      .take_opt("defaults")
      .map(PublisherParams::decode)
      .transpose()?
      .unwrap_or_default();
    let successor = fields
      .take_opt("successor")
      .map(|value| {
        let mut successor = Fields::new(value)?;
        let entry = Successor {
          key: PublicKey::take(&mut successor, "key")?,
          signature: successor.bytes("signature")?,
        };
        closed(successor, "successor")?;
        Ok::<_, CatalogError>(entry)
      })
      .transpose()?;
    let signature = fields.bytes("signature")?;
    ensure(signature.len() == SIGNATURE_LEN, || {
      "header signature has the wrong length".into()
    })?;
    let header = Self {
      catalog,
      owner,
      seq,
      time,
      kind,
      name,
      description,
      homepage,
      contact,
      languages,
      signers,
      revoked,
      defaults,
      successor,
      extensions: fields.finish()?,
      signature,
    };
    header.check()?;
    Ok(header)
  }

  /// The signer entry for `key`, if `key` may publish a branch.
  pub fn signer(&self, key: &KeyId) -> Option<&Signer> {
    self.signers.iter().find(|s| s.key == *key)
  }

  /// Whether a branch version `seq` signed by `key` is valid under this header.
  pub fn allows_branch(&self, key: &KeyId, seq: u64) -> bool {
    self.signer(key).is_some()
      || self
        .revoked
        .iter()
        .any(|r| r.key == *key && seq <= r.last_seq)
  }

  fn unsigned(&self) -> Result<MapBuilder, CatalogError> {
    self.check()?;
    let text = |s: &Option<String>| s.as_ref().map(|s| Value::Text(s.clone()));
    let list = |items: Vec<Value>| (!items.is_empty()).then_some(Value::Array(items));
    let languages = list(
      self
        .languages
        .iter()
        .map(|l| Value::Text(l.clone()))
        .collect(),
    );
    let signers = list(
      self
        .signers
        .iter()
        .map(|s| {
          MapBuilder::new()
            .bytes("key", &s.key.0)
            .text("label", &s.label)
            .build()
        })
        .collect(),
    );
    let revoked = list(
      self
        .revoked
        .iter()
        .map(|r| {
          MapBuilder::new()
            .bytes("key", &r.key.0)
            .uint("last_seq", r.last_seq)
            .build()
        })
        .collect(),
    );
    let successor = self.successor.as_ref().map(|s| {
      MapBuilder::new()
        .bytes("key", s.key.as_bytes())
        .bytes("signature", &s.signature)
        .build()
    });
    let kind = (self.kind != CatalogKind::Content).then(|| Value::Text(self.kind.name().into()));
    Ok(
      MapBuilder::new()
        .uint("format", CATALOG_FORMAT)
        .bytes("catalog", &self.catalog.0)
        .bytes("owner", self.owner.as_bytes())
        .uint("seq", self.seq)
        .uint("time", self.time)
        .opt("kind", kind)
        .text("name", &self.name)
        .opt("description", text(&self.description))
        .opt("homepage", text(&self.homepage))
        .text("contact", &self.contact)
        .opt("languages", languages)
        .opt("signers", signers)
        .opt("revoked", revoked)
        .opt(
          "defaults",
          (!self.defaults.is_empty())
            .then(|| self.defaults.encode())
            .transpose()?,
        )
        .opt("successor", successor)
        .extensions(&self.extensions),
    )
  }

  fn check(&self) -> Result<(), CatalogError> {
    self.defaults.check_standalone()?;
    check_len(&self.name, MAX_NAME, "name")?;
    ensure(!self.name.trim().is_empty(), || {
      "a catalog needs a name".into()
    })?;
    if let Some(description) = &self.description {
      check_len(description, MAX_DESCRIPTION, "description")?;
    }
    if let Some(homepage) = &self.homepage {
      check_len(homepage, MAX_HOMEPAGE, "homepage")?;
    }
    check_len(&self.contact, MAX_CONTACT, "contact")?;
    ensure(!self.contact.trim().is_empty(), || {
      "a catalog needs a contact address for complaints".into()
    })?;
    check_count(&self.languages, MAX_LANGUAGES, "languages")?;
    for language in &self.languages {
      check_len(language, MAX_LANGUAGE, "language")?;
    }
    check_count(&self.signers, MAX_SIGNERS, "signers")?;
    for signer in &self.signers {
      check_len(&signer.label, MAX_LABEL, "signer label")?;
    }
    check_count(&self.revoked, MAX_REVOKED, "revoked")?;
    let mut keys: Vec<_> = self
      .signers
      .iter()
      .map(|s| s.key)
      .chain(self.revoked.iter().map(|r| r.key))
      .collect();
    keys.sort();
    ensure(keys.windows(2).all(|w| w[0] != w[1]), || {
      "a key is listed twice in signers and revoked".into()
    })
  }
}

pub(crate) fn check_format(fields: &mut Fields) -> Result<(), CatalogError> {
  let format = fields.uint("format")?;
  ensure(format == CATALOG_FORMAT, || {
    format!("unsupported catalog format {format}")
  })
}

/// Finishes a map whose keys decide who controls the catalog; an extension
/// key there could mean something to a newer node that this one ignores.
pub(crate) fn closed(fields: Fields, what: &str) -> Result<(), CatalogError> {
  let extensions = fields.finish()?;
  ensure(extensions.is_empty(), || {
    format!("{what} takes no extension keys")
  })
}
