//! The `publish` and `unpublish` commands and license parsing.

use std::path::Path;

use kimquy_catalog::{CatalogId, Jurisdictions, License, RemovalReason, SourceRef};
use kimquy_content::ContentId;
use kimquy_node::{FileInfo, Reply, Request};

use super::args::PublishArgs;
use super::{absolute, change};

pub fn publish(store: &Path, config_path: &Path, args: PublishArgs) -> Result<(), String> {
  let PublishArgs {
    file,
    catalog,
    license,
    basis,
    jurisdictions,
    attribution,
    title,
    path,
    media_type,
    sources,
  } = args;
  let license = parse_license(&license, basis, jurisdictions)?;
  let sources = sources
    .iter()
    .map(|s| {
      let (scheme, id) = s
        .split_once('=')
        .ok_or_else(|| format!("--source {s}: expected scheme=identifier"))?;
      Ok(SourceRef {
        scheme: scheme.into(),
        id: id.into(),
      })
    })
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

fn parse_license(
  id: &str,
  basis: Option<String>,
  jurisdictions: Vec<String>,
) -> Result<License, String> {
  Ok(match id {
    "public-domain" => {
      let basis = basis.ok_or("a public-domain license needs --basis")?;
      let jurisdictions = if jurisdictions.is_empty() {
        return Err(
          "a public-domain license needs --jurisdiction (a country code, or * for everywhere)"
            .into(),
        );
      } else if jurisdictions == ["*"] {
        Jurisdictions::everywhere()
      } else {
        Jurisdictions::countries(jurisdictions)
          .ok_or("jurisdictions are ISO 3166 codes such as US or VN")?
      };
      License::PublicDomain {
        basis,
        jurisdictions,
      }
    }
    "LicenseRef-own-work" => License::OwnWork,
    "unknown" => License::Unknown,
    spdx => License::Spdx(spdx.into()),
  })
}
