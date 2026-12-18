//! The `catalog follow` command: subscribes the node to a catalog in the
//! configuration file, with the space the operator gives it.

use std::fs;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::Path;

use kimquy_catalog::CatalogId;
use kimquy_node::{NodeConfig, parse_size};

/// The space suggested when the operator is asked.
const SUGGESTED_QUOTA: &str = "5 GiB";

pub fn follow(config_path: &Path, catalog: CatalogId, quota: Option<String>) -> Result<(), String> {
  let text = match fs::read_to_string(config_path) {
    Ok(text) => text,
    Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
    Err(e) => return Err(format!("{}: {e}", config_path.display())),
  };
  let current = NodeConfig::parse(&text).map_err(|e| format!("{}: {e}", config_path.display()))?;
  if current.subscriptions().contains(&catalog) {
    return Err(format!(
      "{} already follows {catalog}; change its [catalog.\"{catalog}\"] table instead",
      config_path.display()
    ));
  }
  let quota = match quota {
    Some(quota) => quota,
    None => ask_quota()?,
  };
  if parse_size(&quota).is_none() {
    return Err(format!(
      "{quota} is not a size, such as \"{SUGGESTED_QUOTA}\""
    ));
  }
  let separator = if text.is_empty() || text.ends_with("\n\n") {
    ""
  } else if text.ends_with('\n') {
    "\n"
  } else {
    "\n\n"
  };
  let updated = format!("{text}{separator}[catalog.\"{catalog}\"]\nstorage.quota = \"{quota}\"\n");
  NodeConfig::parse(&updated).map_err(|e| e.to_string())?;
  if let Some(dir) = config_path.parent() {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
  }
  fs::write(config_path, updated).map_err(|e| format!("{}: {e}", config_path.display()))?;
  eprintln!("following {catalog} with {quota}; a running node reads it at its next start");
  Ok(())
}

/// Asks the operator how much space to give, in a terminal.
fn ask_quota() -> Result<String, String> {
  if !io::stdin().is_terminal() {
    return Err(
      "--quota is needed outside a terminal, such as --quota \"5 GiB\" or --quota 0".into(),
    );
  }
  eprint!(
    "Space to give this catalog, which holds its shards for the network (0 to read without holding) [{SUGGESTED_QUOTA}]: "
  );
  io::stderr().flush().map_err(|e| e.to_string())?;
  let mut answer = String::new();
  io::stdin()
    .lock()
    .read_line(&mut answer)
    .map_err(|e| e.to_string())?;
  let answer = answer.trim();
  Ok(if answer.is_empty() {
    SUGGESTED_QUOTA.into()
  } else {
    answer.into()
  })
}
