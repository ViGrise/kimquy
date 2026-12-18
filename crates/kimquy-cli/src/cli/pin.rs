//! The `pin` command: sets `storage.pin` for a catalog the configuration
//! file follows, keeping the rest of the file as it is.

use std::fs;
use std::path::Path;

use kimquy_catalog::CatalogId;
use kimquy_node::NodeConfig;

pub fn pin(config_path: &Path, catalog: CatalogId, none: bool) -> Result<(), String> {
  let text =
    fs::read_to_string(config_path).map_err(|e| format!("{}: {e}", config_path.display()))?;
  let header = format!("[catalog.\"{catalog}\"]");
  let lines: Vec<&str> = text.lines().collect();
  let Some(start) = lines.iter().position(|l| l.trim() == header) else {
    return Err(format!(
      "{} does not follow {catalog} in a {header} table; kimquy catalog follow adds one",
      config_path.display()
    ));
  };
  let end = lines[start + 1..]
    .iter()
    .position(|l| l.trim_start().starts_with('['))
    .map_or(lines.len(), |i| start + 1 + i);
  let value = if none { "none" } else { "full" };
  let setting = format!("storage.pin = \"{value}\"");
  let mut updated: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
  match (start + 1..end).find(|&i| {
    let line = lines[i].trim_start();
    line.starts_with("storage.pin") && line["storage.pin".len()..].trim_start().starts_with('=')
  }) {
    Some(i) => updated[i] = setting,
    None => updated.insert(start + 1, setting),
  }
  let mut updated = updated.join("\n");
  if text.ends_with('\n') {
    updated.push('\n');
  }
  NodeConfig::parse(&updated).map_err(|e| format!("{}: {e}", config_path.display()))?;
  fs::write(config_path, updated).map_err(|e| format!("{}: {e}", config_path.display()))?;
  eprintln!("storage.pin = \"{value}\" for {catalog}; a running node reads it at its next start");
  Ok(())
}
