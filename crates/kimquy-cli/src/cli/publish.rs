//! The `publish` and `unpublish` commands.

use std::path::Path;

use kimquy_catalog::{CatalogId, RemovalReason};
use kimquy_content::ContentId;
use kimquy_node::{FileInfo, Reply, Request, parse_license, parse_source};

use super::args::PublishArgs;
use super::{absolute, change, error, load_config};

pub fn publish(store: &Path, config_path: &Path, args: PublishArgs) -> Result<(), String> {
  let PublishArgs {
    file,
    catalog,
    license,
    license_from,
    basis,
    jurisdictions,
    mut attribution,
    mut title,
    path,
    media_type,
    sources,
  } = args;
  let license = match license_from {
    Some(origin) => {
      let config = load_config(config_path)?;
      let (license, stated) = kimquy_node::license_from(&origin, &config).map_err(error)?;
      attribution = attribution.or(stated.credit);
      title = title.or(stated.title);
      eprintln!(
        "license {}, title {}, credit {}",
        license.id(),
        title.as_deref().unwrap_or("-"),
        attribution.as_deref().unwrap_or("-")
      );
      license
    }
    None => {
      let id = license.ok_or("give --license or --license-from")?;
      parse_license(&id, basis, jurisdictions).map_err(error)?
    }
  };
  let sources = sources
    .iter()
    .map(|s| parse_source(s).map_err(error))
    .collect::<Result<Vec<_>, String>>()?;
  let file_name = file
    .file_name()
    .and_then(|n| n.to_str())
    .ok_or("the file has no usable name")?
    .to_string();
  let info = FileInfo {
    path: path.unwrap_or_else(|| file_name.clone()),
    title: title.unwrap_or(file_name),
    media_type,
    license,
    attribution,
    sources,
  };
  let request = Request::Publish {
    catalog,
    file: absolute(&file)?,
    info,
  };
  let Reply::Content(id) = change(store, config_path, request)? else {
    return Err("the node sent no ContentID".into());
  };
  println!("{id}");
  Ok(())
}

pub fn unpublish(
  store: &Path,
  config_path: &Path,
  content_id: String,
  catalog: CatalogId,
  reason: String,
  note: Option<String>,
) -> Result<(), String> {
  let content: ContentId = content_id.parse()?;
  let reason = RemovalReason::from_name(&reason).map_err(|e| e.to_string())?;
  change(
    store,
    config_path,
    Request::Unpublish {
      catalog,
      content,
      reason,
      note,
    },
  )
  .map(|_| ())
}
