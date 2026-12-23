//! The catalog keys a node holds, and whether somebody checked a copy of the
//! recovery key that goes with each owner key.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use kimquy_catalog::{CatalogId, KeyId, PublicKey, VerifiedCatalog};
use kimquy_content::cbor::{CborError, Fields, MapBuilder, canonical_bytes, decode_canonical};
use kimquy_content::replace_file_synced;

use crate::ownership::{self, KEYS_FOLDER, key_folder};
use crate::publish::now;
use crate::{Catalogs, Given, NodeError};

/// File beside the keys of a catalog with what is known of its recovery key.
const RECOVERY_FILE: &str = "recovery";
const RECOVERY_FORMAT: u64 = 1;

/// What the key a node holds may do in a catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyRole {
  /// It owns the catalog.
  Owner,
  /// It publishes in a catalog that another key owns.
  Signer,
  /// It waits for the owner to add it or to hand the catalog over.
  Asking,
  /// The catalog no longer names it.
  Unused,
}

impl KeyRole {
  /// The role's name in the API and the command line.
  pub fn name(self) -> &'static str {
    match self {
      Self::Owner => "owner",
      Self::Signer => "signer",
      Self::Asking => "asking",
      Self::Unused => "unused",
    }
  }
}

/// The recovery key of a catalog this node owns. The node knows its KeyID,
/// never the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryKey {
  /// Its KeyID.
  pub id: KeyId,
  /// The file this node wrote it to.
  pub written: Option<PathBuf>,
  /// Whether that file is still there.
  pub present: bool,
  /// When somebody last showed this node a copy of it, in seconds since the
  /// Unix epoch.
  pub checked: Option<u64>,
}

/// The key a node holds for one catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogKeys {
  /// The catalog.
  pub catalog: CatalogId,
  /// Its name; empty when the node has no readable head of it.
  pub name: String,
  /// The KeyID of the key.
  pub key: KeyId,
  /// What the key may do.
  pub role: KeyRole,
  /// The folder of the key.
  pub folder: PathBuf,
  /// The recovery key, for an owner.
  pub recovery: Option<RecoveryKey>,
}

impl CatalogKeys {
  /// Every catalog that the store folder `store` holds a key for, by name.
  pub fn list(store: &Path) -> Result<Vec<Self>, NodeError> {
    let entries = match fs::read_dir(store.join(KEYS_FOLDER)) {
      Ok(entries) => entries,
      Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
      Err(e) => return Err(e.into()),
    };
    let catalogs = Catalogs::open(store)?;
    let mut keys = Vec::new();
    for entry in entries {
      let name = entry?.file_name();
      let Some(catalog) = name.to_str().and_then(|name| name.parse().ok()) else {
        continue;
      };
      keys.extend(Self::read(store, &catalogs, catalog)?);
    }
    keys.sort_by(|a, b| (&a.name, a.catalog).cmp(&(&b.name, b.catalog)));
    Ok(keys)
  }

  fn read(
    store: &Path,
    catalogs: &Catalogs,
    catalog: CatalogId,
  ) -> Result<Option<Self>, NodeError> {
    let folder = key_folder(store, &catalog);
    // A head that cannot be read hides what the key may do, not the key.
    let verified = catalogs
      .head(&catalog)
      .ok()
      .flatten()
      .and_then(|head| head.verify().ok())
      .map(|(verified, _)| verified);
    let named = match &verified {
      Some(verified) => ownership::find_key(store, verified)?,
      None => None,
    };
    let (key, role) = match (named, &verified) {
      (Some(found), Some(verified)) => {
        let id = PublicKey::of(&found.key).id();
        let owner = id == verified.owner;
        (
          id,
          if owner {
            KeyRole::Owner
          } else {
            KeyRole::Signer
          },
        )
      }
      _ => {
        let Some((id, asking)) = ownership::unnamed_key(store, &catalog)? else {
          return Ok(None);
        };
        let revoked = verified
          .as_ref()
          .is_some_and(|v| v.header.revoked.iter().any(|revoked| revoked.key == id));
        let role = if asking && !revoked {
          KeyRole::Asking
        } else {
          KeyRole::Unused
        };
        (id, role)
      }
    };
    let recovery = verified
      .as_ref()
      .filter(|_| role == KeyRole::Owner)
      .map(|verified| recovery_of(store, verified));
    Ok(Some(Self {
      catalog,
      name: verified.map(|v| v.header.name).unwrap_or_default(),
      key,
      role,
      folder,
      recovery,
    }))
  }

  /// Checks that `copy` is the recovery key in effect of `catalog`, which this
  /// node has a key of, and remembers that somebody has it.
  pub fn check_recovery_key(
    store: &Path,
    catalog: CatalogId,
    copy: impl Into<Given>,
  ) -> Result<(), NodeError> {
    let copy = copy.into();
    if !ownership::has_keys(store, &catalog) {
      return Err(NodeError::Refused(format!(
        "this node holds no key of catalog {catalog}"
      )));
    }
    if let Given::File(file) = &copy
      && let (Ok(real), Ok(store)) = (fs::canonicalize(file), fs::canonicalize(store))
      && real.starts_with(store)
    {
      return Err(NodeError::Refused(format!(
        "{copy} is in the store folder: whoever steals the owner key from there takes the recovery key, too; keep it on another machine or drive"
      )));
    }
    let (_, verified, _) = ownership::verified_head(&Catalogs::open(store)?, catalog)?;
    ownership::recovery_key(&copy, &verified)?;
    let known = Known::load(store, &catalog).filter(|known| known.key == verified.recovery);
    Known {
      key: verified.recovery,
      written: known.and_then(|known| known.written),
      checked: Some(now()),
    }
    .save(store, &catalog)?;
    shown_for_all(store, &verified.recovery)
  }
}

/// Remembers a copy of the recovery key `key` for every catalog it serves.
fn shown_for_all(store: &Path, key: &KeyId) -> Result<(), NodeError> {
  for one in CatalogKeys::list(store)? {
    let Some(recovery) = one.recovery.filter(|recovery| recovery.id == *key) else {
      continue;
    };
    let known = Known {
      key: *key,
      written: recovery.written,
      checked: Some(now()),
    };
    known.save(store, &one.catalog)?;
  }
  Ok(())
}

/// Refuses a key of this store as a recovery key: whoever steals the store
/// would have both.
pub(crate) fn refuse_key_of_store(store: &Path, key: &KeyId) -> Result<(), NodeError> {
  let own = CatalogKeys::list(store)?;
  if own.iter().any(|one| one.key == *key) {
    return Err(NodeError::Refused(
      "this key signs for a catalog on this node: take a recovery key, which is kept elsewhere"
        .into(),
    ));
  }
  Ok(())
}

fn recovery_of(store: &Path, verified: &VerifiedCatalog) -> RecoveryKey {
  let known = Known::load(store, &verified.id).filter(|known| known.key == verified.recovery);
  let (written, checked) = known.map_or((None, None), |known| (known.written, known.checked));
  RecoveryKey {
    id: verified.recovery,
    present: written.as_ref().is_some_and(|file| file.exists()),
    written,
    checked,
  }
}

/// Remembers the recovery key `key` that `catalog` got: the file this node
/// wrote it to, and whether somebody showed a copy of it. The catalog works
/// without the note, so a failure only leaves this unknown.
pub(crate) fn note_recovery_key(
  store: &Path,
  catalog: &CatalogId,
  key: KeyId,
  file: Option<&Path>,
  shown: bool,
) {
  let known = Known {
    key,
    written: file.map(Path::to_path_buf),
    checked: shown.then(now),
  };
  let noted = known.save(store, catalog).and_then(|()| match shown {
    true => shown_for_all(store, &key),
    false => Ok(()),
  });
  if let Err(error) = noted {
    tracing::warn!(%catalog, %error, "What is known of the recovery key could not be noted");
  }
}

/// What the file [`RECOVERY_FILE`] says.
struct Known {
  key: KeyId,
  written: Option<PathBuf>,
  checked: Option<u64>,
}

impl Known {
  /// `None` when the file is missing or damaged, which only means that a copy
  /// has to be checked again.
  fn load(store: &Path, catalog: &CatalogId) -> Option<Self> {
    let bytes = fs::read(key_folder(store, catalog).join(RECOVERY_FILE)).ok()?;
    Self::decode(&bytes).ok().flatten()
  }

  fn decode(bytes: &[u8]) -> Result<Option<Self>, CborError> {
    let mut fields = Fields::new(decode_canonical(bytes)?)?;
    if fields.uint("format")? != RECOVERY_FORMAT {
      return Ok(None);
    }
    Ok(Some(Self {
      key: KeyId(fields.hash("key")?),
      written: fields.text_opt("written")?.map(PathBuf::from),
      checked: fields.uint_opt("checked")?,
    }))
  }

  fn save(&self, store: &Path, catalog: &CatalogId) -> Result<(), NodeError> {
    let written = self.written.as_ref().map(|file| file.to_string_lossy());
    let map = MapBuilder::new()
      .uint("format", RECOVERY_FORMAT)
      .bytes("key", &self.key.0)
      .opt("written", written.map(|file| file.into_owned().into()))
      .opt("checked", self.checked.map(Into::into));
    let bytes = canonical_bytes(map.build()).map_err(|e| NodeError::Unavailable(e.0))?;
    let file = key_folder(store, catalog).join(RECOVERY_FILE);
    Ok(replace_file_synced(&file, &bytes)?)
  }
}
