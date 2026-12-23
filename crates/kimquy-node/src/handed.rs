//! Keys and requests that a person hands to the node or takes from it: files
//! on the node's machine, or content that came from the person's own.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use kimquy_catalog::{KeyId, PublicKey, SECRET_KEY_LEN, SigningKey};

use crate::NodeError;

/// Something a person gives to the node.
#[derive(Clone, PartialEq, Eq)]
pub enum Given {
  /// A file on the node's machine.
  File(PathBuf),
  /// What a file on another machine holds.
  Content(Vec<u8>),
}

impl fmt::Debug for Given {
  /// Leaves the content out, which may be a secret key.
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Self::File(path) => f.debug_tuple("File").field(path).finish(),
      Self::Content(bytes) => write!(f, "Content({} bytes)", bytes.len()),
    }
  }
}

impl fmt::Display for Given {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Self::File(path) => write!(f, "{}", path.display()),
      Self::Content(_) => write!(f, "the file you sent"),
    }
  }
}

impl<P: AsRef<Path> + ?Sized> From<&P> for Given {
  fn from(path: &P) -> Self {
    Self::File(path.as_ref().to_path_buf())
  }
}

impl Given {
  pub(crate) fn read(&self) -> Result<Vec<u8>, NodeError> {
    match self {
      Self::File(path) => {
        fs::read(path).map_err(|e| NodeError::Refused(format!("cannot read {self}: {e}")))
      }
      Self::Content(bytes) => Ok(bytes.clone()),
    }
  }

  pub(crate) fn key(&self) -> Result<SigningKey, NodeError> {
    let bytes: [u8; SECRET_KEY_LEN] = self.read()?.try_into().map_err(|_| {
      NodeError::Refused(format!(
        "{self} is not a catalog key of {SECRET_KEY_LEN} bytes"
      ))
    })?;
    Ok(SigningKey::from_bytes(&bytes)?)
  }

  /// The KeyID of the secret key it holds.
  pub fn key_id(&self) -> Result<KeyId, NodeError> {
    Ok(PublicKey::of(&self.key()?).id())
  }
}

/// The recovery key that a catalog gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewRecovery {
  /// One the node makes and writes to this new file.
  File(PathBuf),
  /// One that somebody holds elsewhere. The node learns its KeyID alone.
  Held {
    /// Its KeyID.
    key: KeyId,
    /// Whether it was made before and shown for this catalog, so a copy of it
    /// exists.
    shown: bool,
  },
}

impl<P: AsRef<Path> + ?Sized> From<&P> for NewRecovery {
  fn from(path: &P) -> Self {
    Self::File(path.as_ref().to_path_buf())
  }
}
