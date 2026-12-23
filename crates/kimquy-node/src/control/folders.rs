//! Encoding and decoding of what requests and replies say about publish
//! folders.

use ciborium::Value;
use kimquy_catalog::{CatalogId, PublisherParams};
use kimquy_content::cbor::{CborError, Fields, MapBuilder, as_text};

use super::codec::invalid;
use crate::{
  Declared, FileSettings, FolderFile, FolderInside, FolderReport, InnerFolder, Names, NodeError,
  SettledBy,
};

fn cbor(e: CborError) -> NodeError {
  invalid(e.0)
}

pub(super) fn texts(items: &[String]) -> Value {
  Value::Array(items.iter().cloned().map(Value::Text).collect())
}

pub(super) fn read_texts(items: Vec<Value>) -> Result<Vec<String>, NodeError> {
  items
    .into_iter()
    .map(|item| as_text(item, "a name").map_err(cbor))
    .collect()
}

fn encode_names(names: &Names) -> Value {
  MapBuilder::new()
    .uint("total", names.total)
    .value("first", texts(&names.first))
    .build()
}

pub(super) fn encode_folder(report: &FolderReport) -> Value {
  MapBuilder::new()
    .text("path", &report.path.to_string_lossy())
    .bytes("catalog", &report.catalog.0)
    .text("into", &report.into)
    .opt("error", report.error.clone().map(Value::Text))
    .uint("unchanged", report.unchanged)
    .value("published", encode_names(&report.published))
    .value("waiting", encode_names(&report.waiting))
    .value("pending", encode_names(&report.pending))
    .value("left", encode_names(&report.left))
    .value("skipped", encode_names(&report.skipped))
    .build()
}

fn decode_names(value: Value) -> Result<Names, NodeError> {
  let mut fields = Fields::new(value).map_err(cbor)?;
  let total = fields.uint("total").map_err(cbor)?;
  let first = read_texts(fields.array("first").map_err(cbor)?)?;
  Ok(Names { total, first })
}

pub(super) fn decode_folder(value: Value) -> Result<FolderReport, NodeError> {
  let mut fields = Fields::new(value).map_err(cbor)?;
  Ok(FolderReport {
    path: fields.text("path").map_err(cbor)?.into(),
    catalog: CatalogId(fields.hash("catalog").map_err(cbor)?),
    into: fields.text("into").map_err(cbor)?,
    error: fields.text_opt("error").map_err(cbor)?,
    unchanged: fields.uint("unchanged").map_err(cbor)?,
    published: decode_names(fields.take("published").map_err(cbor)?)?,
    waiting: decode_names(fields.take("waiting").map_err(cbor)?)?,
    pending: decode_names(fields.take("pending").map_err(cbor)?)?,
    left: decode_names(fields.take("left").map_err(cbor)?)?,
    skipped: decode_names(fields.take("skipped").map_err(cbor)?)?,
  })
}

/// The part of a file's settings that a declaration holds.
pub(super) fn encode_settings(settings: &FileSettings) -> Value {
  let text = |value: &Option<String>| value.clone().map(Value::Text);
  MapBuilder::new()
    .opt("license", text(&settings.license))
    .opt("basis", text(&settings.basis))
    .opt(
      "jurisdictions",
      settings.jurisdictions.as_deref().map(texts),
    )
    .opt("attribution", text(&settings.attribution))
    .opt("title", text(&settings.title))
    .opt("sources", settings.sources.as_deref().map(texts))
    .build()
}

pub(super) fn decode_settings(value: Value) -> Result<FileSettings, NodeError> {
  let mut fields = Fields::new(value).map_err(cbor)?;
  let settings = FileSettings {
    license: fields.text_opt("license").map_err(cbor)?,
    basis: fields.text_opt("basis").map_err(cbor)?,
    jurisdictions: fields
      .array_opt("jurisdictions")
      .map_err(cbor)?
      .map(read_texts)
      .transpose()?,
    attribution: fields.text_opt("attribution").map_err(cbor)?,
    title: fields.text_opt("title").map_err(cbor)?,
    sources: fields
      .array_opt("sources")
      .map_err(cbor)?
      .map(read_texts)
      .transpose()?,
    encoding: PublisherParams::default(),
  };
  fields.finish().map_err(cbor)?;
  Ok(settings)
}

pub(super) fn encode_declared(declared: &Declared) -> Value {
  MapBuilder::new()
    .uint("files", declared.files)
    .uint("folders", declared.folders)
    .value("sidecars", encode_names(&declared.sidecars))
    .build()
}

pub(super) fn decode_declared(value: Value) -> Result<Declared, NodeError> {
  let mut fields = Fields::new(value).map_err(cbor)?;
  Ok(Declared {
    files: fields.uint("files").map_err(cbor)?,
    folders: fields.uint("folders").map_err(cbor)?,
    sidecars: decode_names(fields.take("sidecars").map_err(cbor)?)?,
  })
}

pub(super) fn encode_inside(inside: &FolderInside) -> Value {
  let folder = |folder: &InnerFolder| {
    MapBuilder::new()
      .text("name", &folder.name)
      .opt("license", folder.license.clone().map(Value::Text))
      .uint("files", folder.files)
      .uint("pending", folder.pending)
      .uint("own", folder.own)
      .build()
  };
  let file = |file: &FolderFile| {
    let (by, folder) = match &file.by {
      SettledBy::Sidecar => ("sidecar", None),
      SettledBy::File => ("file", None),
      SettledBy::Folder(name) => ("folder", Some(name.clone())),
      SettledBy::PublishFolder => ("publish-folder", None),
    };
    MapBuilder::new()
      .text("name", &file.name)
      .opt("license", file.license.clone().map(Value::Text))
      .text("by", by)
      .opt("folder", folder.map(Value::Text))
      .build()
  };
  MapBuilder::new()
    .opt("license", inside.license.clone().map(Value::Text))
    .value(
      "folders",
      Value::Array(inside.folders.iter().map(folder).collect()),
    )
    .value(
      "files",
      Value::Array(inside.files.iter().map(file).collect()),
    )
    .uint("own", inside.own)
    .uint("more", inside.more)
    .build()
}

pub(super) fn decode_inside(value: Value) -> Result<FolderInside, NodeError> {
  let mut fields = Fields::new(value).map_err(cbor)?;
  let folder = |value| {
    let mut fields = Fields::new(value).map_err(cbor)?;
    Ok(InnerFolder {
      name: fields.text("name").map_err(cbor)?,
      license: fields.text_opt("license").map_err(cbor)?,
      files: fields.uint("files").map_err(cbor)?,
      pending: fields.uint("pending").map_err(cbor)?,
      own: fields.uint("own").map_err(cbor)?,
    })
  };
  let file = |value| {
    let mut fields = Fields::new(value).map_err(cbor)?;
    let folder = fields.text_opt("folder").map_err(cbor)?;
    let by = match (fields.text("by").map_err(cbor)?.as_str(), folder) {
      ("sidecar", _) => SettledBy::Sidecar,
      ("file", _) => SettledBy::File,
      ("folder", Some(folder)) => SettledBy::Folder(folder),
      ("publish-folder", _) => SettledBy::PublishFolder,
      (other, _) => return Err(invalid(format!("unknown origin of a license {other}"))),
    };
    Ok(FolderFile {
      name: fields.text("name").map_err(cbor)?,
      license: fields.text_opt("license").map_err(cbor)?,
      by,
    })
  };
  Ok(FolderInside {
    license: fields.text_opt("license").map_err(cbor)?,
    folders: fields
      .array("folders")
      .map_err(cbor)?
      .into_iter()
      .map(folder)
      .collect::<Result<_, NodeError>>()?,
    files: fields
      .array("files")
      .map_err(cbor)?
      .into_iter()
      .map(file)
      .collect::<Result<_, NodeError>>()?,
    own: fields.uint("own").map_err(cbor)?,
    more: fields.uint("more").map_err(cbor)?,
  })
}
