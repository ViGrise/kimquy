//! The `mount` and `unmount` commands.

use std::path::{Path, PathBuf};

use kimquy_node::Request;

use super::{absolute, change};

pub fn mount(store: &Path, config_path: &Path, folder: PathBuf) -> Result<(), String> {
  let folder = absolute(&folder)?;
  change(
    store,
    config_path,
    Request::Mount {
      folder: folder.clone(),
    },
  )?;
  println!("mounted on {}", folder.display());
  Ok(())
}

pub fn unmount(store: &Path, config_path: &Path, folder: PathBuf) -> Result<(), String> {
  let folder = absolute(&folder)?;
  change(store, config_path, Request::Unmount { folder }).map(drop)
}
