//! Encoding and decoding of files on their way into a catalog.

use std::path::PathBuf;

use ciborium::Value;
use kimquy_catalog::{License, SourceRef};
use kimquy_content::ContentId;
use kimquy_content::cbor::{CborError, Fields, MapBuilder};

use super::codec::{absolute, invalid, path_text};
use crate::{Arrived, FileInfo, NodeError};

fn cbor(e: CborError) -> NodeError {
  invalid(e.0)
}

pub(super) fn encode_info(info: &FileInfo) -> Result<Value, NodeError> {
  let source = |source: &SourceRef| {
    Value::Array(vec![
      Value::Text(source.scheme.clone()),
      Value::Text(source.id.clone()),
    ])
  };
  Ok(
    MapBuilder::new()
      .text("path", &info.path)
      .text("title", &info.title)
      .opt("media_type", info.media_type.clone().map(Value::Text))
      .value(
        "sources",
        Value::Array(info.sources.iter().map(source).collect()),
      )
      .value("license", info.license.encode(info.attribution.as_deref())?)
      .build(),
  )
}

pub(super) fn decode_info(value: Value) -> Result<FileInfo, NodeError> {
  let source = |pair: Value| {
    let pair = match pair {
      Value::Array(pair) => <[Value; 2]>::try_from(pair).ok(),
      _ => None,
    };
    match pair {
      Some([Value::Text(scheme), Value::Text(id)]) => Ok(SourceRef { scheme, id }),
      _ => Err(invalid("a source is a scheme and an identifier")),
    }
  };
  let mut fields = Fields::new(value).map_err(cbor)?;
  let (license, attribution) = License::decode(fields.take("license").map_err(cbor)?)?;
  let info = FileInfo {
    path: fields.text("path").map_err(cbor)?,
    title: fields.text("title").map_err(cbor)?,
    media_type: fields.text_opt("media_type").map_err(cbor)?,
    license,
    attribution,
    sources: fields
      .array("sources")
      .map_err(cbor)?
      .into_iter()
      .map(source)
      .collect::<Result<_, _>>()?,
  };
  fields.finish().map_err(cbor)?;
  Ok(info)
}

/// Files, each with what `about` tells of it.
pub(super) fn encode_files<T>(
  files: &[(PathBuf, T)],
  about: impl Fn(&T) -> Result<Value, NodeError>,
) -> Result<Value, NodeError> {
  let file = |(file, of): &(PathBuf, T)| {
    Ok(
      MapBuilder::new()
        .text("file", path_text(file)?)
        .value("about", about(of)?)
        .build(),
    )
  };
  let files = files.iter().map(file);
  Ok(Value::Array(files.collect::<Result<_, NodeError>>()?))
}

pub(super) fn decode_files<T>(
  files: Vec<Value>,
  about: impl Fn(Value) -> Result<T, NodeError>,
) -> Result<Vec<(PathBuf, T)>, NodeError> {
  let file = |file| {
    let mut fields = Fields::new(file).map_err(cbor)?;
    let path = absolute(fields.text("file").map_err(cbor)?)?;
    Ok((path, about(fields.take("about").map_err(cbor)?)?))
  };
  files.into_iter().map(file).collect()
}

pub(super) fn encode_arrived(arrived: &[Result<Arrived, String>]) -> Value {
  let one = |one: &Result<Arrived, String>| {
    let map = MapBuilder::new();
    match one {
      Ok(Arrived::Published(content)) => map.bytes("content", &content.0),
      Ok(Arrived::Placed) => map,
      Ok(Arrived::There(path)) => map.text("there", path),
      Err(error) => map.text("error", error),
    }
    .build()
  };
  Value::Array(arrived.iter().map(one).collect())
}

pub(super) fn decode_arrived(
  arrived: Vec<Value>,
) -> Result<Vec<Result<Arrived, String>>, NodeError> {
  let one = |one| {
    let mut fields = Fields::new(one).map_err(cbor)?;
    if let Some(error) = fields.text_opt("error").map_err(cbor)? {
      return Ok(Err(error));
    }
    if let Some(path) = fields.text_opt("there").map_err(cbor)? {
      return Ok(Ok(Arrived::There(path)));
    }
    let content = fields.hash_opt("content").map_err(cbor)?;
    Ok(Ok(content.map_or(Arrived::Placed, |c| {
      Arrived::Published(ContentId(c))
    })))
  };
  arrived.into_iter().map(one).collect()
}
