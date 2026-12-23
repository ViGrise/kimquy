//! Which files of this machine an interface may show and change: those under
//! a publish folder or a folder of `files.folders`, without hidden names,
//! symbolic links, the store folder and the configuration file.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::{NodeConfig, NodeError};

/// The folders whose files may be shown and changed, called roots.
#[derive(Debug, Clone)]
pub struct FileRoots {
  roots: Vec<PathBuf>,
  /// The store folder and the configuration file, which hold the node's keys
  /// and say what it runs.
  kept: Vec<PathBuf>,
}

impl FileRoots {
  /// The roots of the node with this configuration and store folder.
  pub fn of(config: &NodeConfig, store_folder: &Path) -> Result<Self, NodeError> {
    let mut roots: Vec<PathBuf> = config.folders().iter().map(|f| f.path.clone()).collect();
    for folder in config.file_folders()? {
      if !roots.contains(&folder) {
        roots.push(folder);
      }
    }
    let kept = [Some(store_folder), config.file()];
    Ok(Self {
      roots,
      kept: kept.into_iter().flatten().map(real_path).collect(),
    })
  }

  /// The roots as they are configured, the publish folders first.
  pub fn all(&self) -> &[PathBuf] {
    &self.roots
  }

  /// The path the system knows the root `root` by.
  pub fn root(&self, root: &Path) -> Result<PathBuf, NodeError> {
    if !self.roots.iter().any(|one| one == root) {
      return Err(refused(format!(
        "{} is neither a publish folder nor in files.folders",
        root.display()
      )));
    }
    let at = fs::canonicalize(root)
      .map_err(|e| NodeError::Unavailable(format!("{} cannot be opened: {e}", root.display())))?;
    if !at.is_dir() {
      return Err(NodeError::Unavailable(format!(
        "{} is not a folder",
        root.display()
      )));
    }
    if self.is_kept(&at) {
      return Err(refused(format!(
        "{} belongs to the node itself",
        root.display()
      )));
    }
    Ok(at)
  }

  /// The file or folder at `path` below `root`, with `/` between names; an
  /// empty path is the root.
  pub fn find(&self, root: &Path, path: &str) -> Result<PathBuf, NodeError> {
    match self.look(root, path)? {
      (at, true) => Ok(at),
      (_, false) => Err(refused(format!("{path} is not there"))),
    }
  }

  /// The file at `path` below `root`.
  pub fn file(&self, root: &Path, path: &str) -> Result<PathBuf, NodeError> {
    let at = self.find(root, path)?;
    if !at.is_file() {
      return Err(refused(format!("{path} is not a file")));
    }
    Ok(at)
  }

  /// The place of `path` below `root`, and whether something is there.
  pub(super) fn look(&self, root: &Path, path: &str) -> Result<(PathBuf, bool), NodeError> {
    let mut at = self.root(root)?;
    let mut there = true;
    for name in path.split('/').filter(|_| !path.is_empty()) {
      check_name(name)?;
      at.push(name);
      if !there {
        continue;
      }
      match fs::symlink_metadata(&at) {
        Ok(found) if found.is_symlink() => {
          return Err(refused(format!(
            "{path} goes over a symbolic link, which could lead anywhere"
          )));
        }
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => there = false,
        Err(e) => return Err(e.into()),
      }
    }
    // A system that takes names in other letters gives the one it has.
    let at = real_path(&at);
    if self.is_kept(&at) {
      return Err(refused(format!("{path} belongs to the node itself")));
    }
    Ok((at, there))
  }

  /// Whether `at` is the store folder or the configuration file, or in it.
  pub(super) fn is_kept(&self, at: &Path) -> bool {
    self.kept.iter().any(|kept| at.starts_with(kept))
  }

  /// Checks that `at` may leave its place, which a root and a folder with
  /// another root or files of the node may not.
  pub(super) fn check_movable(&self, at: &Path) -> Result<(), NodeError> {
    let roots = self.roots.iter().map(|root| real_path(root));
    if let Some(root) = roots.into_iter().find(|root| root.starts_with(at)) {
      return Err(refused(format!(
        "{} is a folder the node was given; take it out of the settings first",
        root.display()
      )));
    }
    if self.kept.iter().any(|kept| kept.starts_with(at)) {
      return Err(refused(format!(
        "{} holds files of the node itself",
        at.display()
      )));
    }
    Ok(())
  }
}

pub(super) fn refused(message: String) -> NodeError {
  NodeError::Refused(message)
}

/// Checks that `name` is the name of one file that is not hidden.
pub(super) fn check_name(name: &str) -> Result<(), NodeError> {
  let mut parts = Path::new(name).components();
  let one =
    matches!((parts.next(), parts.next()), (Some(Component::Normal(part)), None) if part == name);
  // Windows gives some signs a meaning in paths.
  let odd =
    name.contains('\0') || cfg!(windows) && name.contains(['<', '>', ':', '"', '|', '?', '*']);
  if !one || odd {
    return Err(refused(format!("{name:?} cannot name a file")));
  }
  if name.starts_with('.') {
    return Err(refused(format!(
      "{name} is a hidden name, which is left alone"
    )));
  }
  Ok(())
}

/// The path without links and in the letters of the system, as far as it
/// exists.
fn real_path(path: &Path) -> PathBuf {
  for there in path.ancestors() {
    if let Ok(real) = fs::canonicalize(there) {
      return match path.strip_prefix(there) {
        Ok(rest) if rest.as_os_str().is_empty() => real,
        Ok(rest) => real.join(rest),
        Err(_) => path.to_path_buf(),
      };
    }
  }
  path.to_path_buf()
}
