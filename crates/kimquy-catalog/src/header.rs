//! The genesis, the signed header, owner handoffs and recovery resets.

use ciborium::Value;
use kimquy_content::HASH_LEN;
use kimquy_content::cbor::{Fields, MapBuilder, as_text, canonical_bytes, decode_canonical};

use crate::keys::{SIGNATURE_LEN, sign};
use crate::{CATALOG_FORMAT, CatalogError, CatalogId, PublicKey, PublisherParams, SigningKey};
use crate::{check_count, check_len, ensure};

const HEADER_DOMAIN: &str = "kimquy-catalog-header-v1";
const SUCCESSOR_DOMAIN: &str = "kimquy-catalog-successor-v1";
const RESET_DOMAIN: &str = "kimquy-catalog-reset-v1";

const MAX_HEADER: usize = 256 * 1024;
const MAX_NAME: usize = 256;
const MAX_DESCRIPTION: usize = 16 * 1024;
const MAX_HOMEPAGE: usize = 2048;
const MAX_CONTACT: usize = 512;
const MAX_LANGUAGES: usize = 32;
const MAX_LANGUAGE: usize = 35;
const MAX_SIGNERS: usize = 256;
const MAX_LABEL: usize = 256;
const MAX_REVOKED: usize = 1024;
const MAX_RESET: usize = 4096;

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

/// The first owner key and the first recovery key hash of a catalog. Its
/// hash is the [`CatalogId`], so a stolen owner key cannot name a different
/// recovery key for the catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Genesis {
  /// The genesis owner key.
  pub owner: PublicKey,
  /// BLAKE3 hash of the first recovery key.
  pub recovery_key_hash: [u8; HASH_LEN],
}

impl Genesis {
  /// Encodes the genesis.
  pub fn encode(&self) -> Result<Vec<u8>, CatalogError> {
    let map = MapBuilder::new()
      .uint("format", CATALOG_FORMAT)
      .bytes("owner", &self.owner.0)
      .bytes("recovery_key_hash", &self.recovery_key_hash);
    Ok(canonical_bytes(map.build())?)
  }

  /// Decodes a genesis.
  pub fn decode(bytes: &[u8]) -> Result<Self, CatalogError> {
    ensure(bytes.len() <= MAX_RESET, || "genesis is too large".into())?;
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    check_format(&mut fields)?;
    let genesis = Self {
      owner: PublicKey(fields.hash("owner")?),
      recovery_key_hash: fields.hash("recovery_key_hash")?,
    };
    closed(fields, "genesis")?;
    Ok(genesis)
  }

  /// The catalog's identifier.
  pub fn id(&self) -> Result<CatalogId, CatalogError> {
    Ok(CatalogId(*blake3::hash(&self.encode()?).as_bytes()))
  }
}

/// A key allowed to publish a branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signer {
  /// The signer's public key.
  pub key: PublicKey,
  /// Who holds the key, such as a machine or a team.
  pub label: String,
}

/// A former signer and the last branch version whose content stays valid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revoked {
  /// The former signer's public key.
  pub key: PublicKey,
  /// Branch versions after this one are ignored.
  pub last_seq: u64,
}

/// The next owner key, named in the last header signed by an owner key that
/// is being retired. The next key signs the CatalogID and the header version
/// to show its holder accepts the handoff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Successor {
  /// The next owner key.
  pub key: PublicKey,
  signature: Vec<u8>,
}

impl Successor {
  /// Accepts ownership of `catalog` from header version `seq` on.
  pub fn sign(next: &SigningKey, catalog: CatalogId, seq: u64) -> Result<Self, CatalogError> {
    Ok(Self {
      key: PublicKey::of(next),
      signature: sign(next, SUCCESSOR_DOMAIN, successor_claim(catalog, seq))?,
    })
  }

  pub(crate) fn verify(&self, catalog: CatalogId, seq: u64) -> Result<(), CatalogError> {
    self.key.verify(
      SUCCESSOR_DOMAIN,
      successor_claim(catalog, seq),
      &self.signature,
    )
  }
}

fn successor_claim(catalog: CatalogId, seq: u64) -> Value {
  MapBuilder::new()
    .bytes("catalog", &catalog.0)
    .uint("seq", seq)
    .build()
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
      owner: PublicKey([0; 32]),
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
    let owner = PublicKey(fields.hash("owner")?);
    let seq = fields.uint("seq")?;
    let time = fields.uint("time")?;
    let kind = match fields.text_opt("kind")?.as_deref() {
      None | Some("content") => CatalogKind::Content,
      Some("directory") => CatalogKind::Directory,
      Some("blocklist") => CatalogKind::Blocklist,
      Some(other) => {
        return Err(CatalogError::Invalid(format!(
          "unknown catalog kind {other}"
        )));
      }
    };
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
          key: PublicKey(signer.hash("key")?),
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
          key: PublicKey(revoked.hash("key")?),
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
          key: PublicKey(successor.hash("key")?),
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
  pub fn signer(&self, key: &PublicKey) -> Option<&Signer> {
    self.signers.iter().find(|s| s.key == *key)
  }

  /// Whether a branch version `seq` signed by `key` is valid under this header.
  pub fn allows_branch(&self, key: &PublicKey, seq: u64) -> bool {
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
        .bytes("key", &s.key.0)
        .bytes("signature", &s.signature)
        .build()
    });
    let kind = match self.kind {
      CatalogKind::Content => None,
      CatalogKind::Directory => Some(Value::Text("directory".into())),
      CatalogKind::Blocklist => Some(Value::Text("blocklist".into())),
    };
    Ok(
      MapBuilder::new()
        .uint("format", CATALOG_FORMAT)
        .bytes("catalog", &self.catalog.0)
        .bytes("owner", &self.owner.0)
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

/// A recovery reset: the recovery key of the current epoch names a new owner
/// key and the next recovery key hash. Headers after `seq` signed by earlier
/// owner keys are dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reset {
  /// The catalog.
  pub catalog: CatalogId,
  /// Number of this reset: 1 for the first, then one more for each.
  pub epoch: u64,
  /// Last header version made before the old owner key was lost.
  pub seq: u64,
  /// The new owner key, from header version `seq + 1` on.
  pub owner: PublicKey,
  /// BLAKE3 hash of the next recovery key.
  pub recovery_key_hash: [u8; HASH_LEN],
  /// The recovery key that signs this reset.
  pub recovery: PublicKey,
  /// When the reset was signed, in seconds since the Unix epoch.
  pub time: u64,
  signature: Vec<u8>,
}

impl Reset {
  /// Signs a reset with the recovery key of epoch `epoch - 1`.
  pub fn sign(
    recovery: &SigningKey,
    catalog: CatalogId,
    epoch: u64,
    seq: u64,
    owner: PublicKey,
    recovery_key_hash: [u8; HASH_LEN],
    time: u64,
  ) -> Result<Self, CatalogError> {
    let mut reset = Self {
      catalog,
      epoch,
      seq,
      owner,
      recovery_key_hash,
      recovery: PublicKey::of(recovery),
      time,
      signature: Vec::new(),
    };
    reset.signature = sign(recovery, RESET_DOMAIN, reset.unsigned().build())?;
    Ok(reset)
  }

  pub(crate) fn verify_signature(&self) -> Result<(), CatalogError> {
    self
      .recovery
      .verify(RESET_DOMAIN, self.unsigned().build(), &self.signature)
  }

  /// Encodes the signed reset.
  pub fn encode(&self) -> Result<Vec<u8>, CatalogError> {
    Ok(canonical_bytes(
      self.unsigned().bytes("signature", &self.signature).build(),
    )?)
  }

  /// Decodes a signed reset.
  pub fn decode(bytes: &[u8]) -> Result<Self, CatalogError> {
    ensure(bytes.len() <= MAX_RESET, || "reset is too large".into())?;
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    check_format(&mut fields)?;
    let reset = Self {
      catalog: CatalogId(fields.hash("catalog")?),
      epoch: fields.uint("epoch")?,
      seq: fields.uint("seq")?,
      owner: PublicKey(fields.hash("owner")?),
      recovery_key_hash: fields.hash("recovery_key_hash")?,
      recovery: PublicKey(fields.hash("recovery")?),
      time: fields.uint("time")?,
      signature: fields.bytes("signature")?,
    };
    closed(fields, "reset")?;
    Ok(reset)
  }

  fn unsigned(&self) -> MapBuilder {
    MapBuilder::new()
      .uint("format", CATALOG_FORMAT)
      .bytes("catalog", &self.catalog.0)
      .uint("epoch", self.epoch)
      .uint("seq", self.seq)
      .bytes("owner", &self.owner.0)
      .bytes("recovery_key_hash", &self.recovery_key_hash)
      .bytes("recovery", &self.recovery.0)
      .uint("time", self.time)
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
