//! The `catalog follow` command: subscribes the node to a catalog in the
//! configuration file, with the space the operator gives it.

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::Path;

use kimquy_catalog::CatalogId;
use kimquy_node::{ConfigEdit, NodeConfig, parse_size};

use super::{error, reload};

/// The space suggested when the operator is asked.
const SUGGESTED_QUOTA: &str = "5 GiB";

pub fn follow(
  store: &Path,
  config_path: &Path,
  catalog: CatalogId,
  quota: Option<String>,
) -> Result<(), String> {
  if NodeConfig::load(config_path)
    .map_err(error)?
    .subscriptions()
    .contains(&catalog)
  {
    return Err(format!(
      "{} already follows {catalog}; change its [catalog.\"{catalog}\"] table instead",
      config_path.display()
    ));
  }
  let quota = match quota {
    Some(quota) => quota,
    None => ask_quota()?,
  };
  let space = parse_size(&quota)
    .ok_or_else(|| format!("{quota} is not a size, such as \"{SUGGESTED_QUOTA}\""))?;
  NodeConfig::edit(config_path, &[ConfigEdit::Follow(catalog, space)]).map_err(error)?;
  eprintln!(
    "following {catalog} with {quota}, locked: files it adds later wait for kimquy catalog approve; {}",
    reload(store, config_path)?
  );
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
