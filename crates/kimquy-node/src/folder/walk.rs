//! The files of a publish folder: every regular file under it, without
//! following symbolic links, leaving out hidden names, sidecars, the store
//! folder and what `.kimquyignore` excludes.

use std::fs;
use std::path::{Path, PathBuf};

use ignore::gitignore::{Gitignore, GitignoreBuilder};

use super::SIDECAR_SUFFIX;
use crate::NodeError;

/// The ignore file at the root of a publish folder, in `.gitignore` syntax.
pub const IGNORE_FILE: &str = ".kimquyignore";

/// The files under `root`, sorted. `store_folder` is left out when it lies
/// inside the folder.
pub(super) fn files(root: &Path, store_folder: &Path) -> Result<Vec<PathBuf>, NodeError> {
  let ignore = ignore_rules(root)?;
  let store = fs::canonicalize(store_folder).ok();
  let mut found = Vec::new();
  let mut folders = vec![root.to_path_buf()];
  while let Some(folder) = folders.pop() {
    for entry in fs::read_dir(&folder)? {
      let entry = entry?;
      let path = entry.path();
      let hidden = entry.file_name().to_string_lossy().starts_with('.');
      let kind = entry.file_type()?;
      if hidden || kind.is_symlink() {
        continue;
      }
      if kind.is_dir() {
        if !ignore.matched(&path, true).is_ignore() && Some(&path) != store.as_ref() {
          folders.push(path);
        }
      } else if kind.is_file()
        && !path.to_string_lossy().ends_with(SIDECAR_SUFFIX)
        && !ignore.matched(&path, false).is_ignore()
      {
        found.push(path);
      }
    }
  }
  found.sort();
  Ok(found)
}

fn ignore_rules(root: &Path) -> Result<Gitignore, NodeError> {
  let mut builder = GitignoreBuilder::new(root);
  let file = root.join(IGNORE_FILE);
  if file.is_file()
    && let Some(e) = builder.add(&file)
  {
    return Err(NodeError::Config(format!("{}: {e}", file.display())));
  }
  builder
    .build()
    .map_err(|e| NodeError::Config(format!("{}: {e}", file.display())))
}
