//! The commands of locked catalogs: `catalog lock`, `unlock`, `review` and
//! `approve`.

use std::path::Path;

use kimquy_catalog::CatalogId;
use kimquy_content::ContentId;
use kimquy_node::{ConfigEdit, NodeConfig, Reply, Request, Value};

use super::{change, error, hex, reload};

pub fn lock(
  store: &Path,
  config_path: &Path,
  catalog: CatalogId,
  locked: bool,
) -> Result<(), String> {
  let edit = ConfigEdit::Set(Some(catalog), "updates.lock".into(), Value::Flag(locked));
  NodeConfig::edit(config_path, &[edit]).map_err(|e| {
    format!(
      "{}; kimquy catalog follow adds a catalog to {}",
      error(e),
      config_path.display()
    )
  })?;
  let what = if locked {
    "is locked: files it adds wait for your approval"
  } else {
    "is unlocked: this node takes the files it adds"
  };
  eprintln!("catalog {catalog} {what}; {}", reload(store, config_path)?);
  Ok(())
}

pub fn review(store: &Path, config_path: &Path, catalog: CatalogId) -> Result<(), String> {
  let reply = change(store, config_path, Request::Review { catalog })?;
  let Reply::Waiting(waiting) = reply else {
    return Err("the node sent no list".into());
  };
  if waiting.total == 0 {
    eprintln!("no file of catalog {catalog} waits for approval");
    return Ok(());
  }
  for file in &waiting.files {
    let replaces = file.replaces.as_ref();
    let replaces = replaces.map_or(String::new(), |old| format!("  (new version of {old})"));
    println!(
      "{}  {}  [{}]  {} bytes  {}{replaces}",
      file.content, file.path, file.license, file.size, file.title
    );
  }
  let unlisted = waiting.total - waiting.files.len() as u64;
  if unlisted > 0 {
    eprintln!("and {unlisted} more, which kimquy store ls lists with the others");
  }
  eprintln!(
    "{} files wait; approve them with kimquy catalog approve {catalog} --version {}",
    waiting.total,
    hex(&waiting.version)
  );
  Ok(())
}

pub fn approve(
  store: &Path,
  config_path: &Path,
  catalog: CatalogId,
  files: &[String],
  version: Option<&str>,
) -> Result<(), String> {
  let files = files
    .iter()
    .map(|file| {
      file
        .parse::<ContentId>()
        .map_err(|_| format!("{file} is not a ContentID"))
    })
    .collect::<Result<_, _>>()?;
  // A version is a hash, written as a CatalogID is.
  let version = version
    .map(|v| v.parse::<CatalogId>().map(|v| v.0))
    .transpose()
    .map_err(|_| "--version takes the 64 hexadecimal digits kimquy catalog review printed")?;
  let request = Request::Approve {
    catalog,
    version,
    files,
  };
  let Reply::Approved(count) = change(store, config_path, request)? else {
    return Err("the node sent an unexpected answer".into());
  };
  eprintln!("{count} files of catalog {catalog} approved");
  Ok(())
}
