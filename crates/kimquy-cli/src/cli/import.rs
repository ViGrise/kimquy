//! The `import` command.

use std::path::{Path, PathBuf};

use kimquy_node::{Reply, Request};

use super::{absolute, change};

pub fn import(store: &Path, config_path: &Path, folder: PathBuf) -> Result<(), String> {
  let request = Request::Import {
    folder: absolute(&folder)?,
  };
  let Reply::Imported(imported) = change(store, config_path, request)? else {
    return Err("the node sent no import report".into());
  };
  println!(
    "imported {} of {} files hashed; {} left out because their layout differs, {} files or folders could not be read",
    imported.imported, imported.hashed, imported.mismatched, imported.unreadable
  );
  Ok(())
}
