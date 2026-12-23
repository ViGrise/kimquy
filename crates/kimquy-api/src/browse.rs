//! Folders of the node's machine, for a person who picks a path in a browser
//! or from another machine.

use std::fs;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};

use serde_json::{Value as Json, json};

use crate::ApiError;
use crate::error::refused;

/// Most names of one folder that are shown.
const MOST: usize = 2000;

/// The folders and files in `path`, by name and without the hidden ones. A
/// path that is a file, or that is not there yet, shows the closest folder
/// above it; `None` shows the home folder of the node's account.
pub(crate) fn browse(path: Option<PathBuf>) -> Result<Json, ApiError> {
  let start = match path {
    Some(path) => path,
    None => std::env::home_dir().ok_or_else(|| refused("this account has no home folder"))?,
  };
  let folder = start
    .ancestors()
    .find(|path| path.is_dir())
    .ok_or_else(|| refused(format!("{} is not on this machine", start.display())))?;
  let (mut folders, mut files) = (Vec::new(), Vec::new());
  let entries =
    fs::read_dir(folder).map_err(|e| refused(format!("cannot open {}: {e}", folder.display())))?;
  for entry in entries.flatten() {
    // A name that is not Unicode cannot travel as text.
    let Ok(name) = entry.file_name().into_string() else {
      continue;
    };
    if name.starts_with('.') {
      continue;
    }
    if entry.path().is_dir() {
      folders.push(name);
    } else {
      files.push(name);
    }
  }
  let more = folders.len() + files.len() > MOST;
  for names in [&mut folders, &mut files] {
    names.sort_by_cached_key(|name| name.to_lowercase());
  }
  folders.truncate(MOST);
  files.truncate(MOST - folders.len());
  let shown = |path: &Path| path.to_string_lossy().into_owned();
  let list = |names: Vec<String>| -> Vec<Json> {
    let entry = |name: String| json!({ "path": shown(&folder.join(&name)), "name": name });
    names.into_iter().map(entry).collect()
  };
  Ok(json!({
    "path": shown(folder),
    "parent": folder.parent().map(shown),
    "separator": MAIN_SEPARATOR,
    "folders": list(folders),
    "files": list(files),
    "more": more,
  }))
}
