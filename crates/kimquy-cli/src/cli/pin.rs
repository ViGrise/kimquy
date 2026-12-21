//! The `pin` command: sets `storage.pin` for a catalog the configuration
//! file follows, keeping the rest of the file as it is.

use std::path::Path;

use kimquy_catalog::CatalogId;
use kimquy_node::{ConfigEdit, NodeConfig, Value};

use super::{error, reload};

pub fn pin(store: &Path, config_path: &Path, catalog: CatalogId, none: bool) -> Result<(), String> {
  let value = if none { "none" } else { "full" };
  let edit = ConfigEdit::Set(
    Some(catalog),
    "storage.pin".into(),
    Value::Text(value.into()),
  );
  NodeConfig::edit(config_path, &[edit]).map_err(|e| {
    format!(
      "{}; kimquy catalog follow adds a catalog to {}",
      error(e),
      config_path.display()
    )
  })?;
  eprintln!(
    "storage.pin = \"{value}\" for {catalog}; {}",
    reload(store, config_path)?
  );
  Ok(())
}
