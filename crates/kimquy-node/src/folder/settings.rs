//! Publish folder settings: the `[[folder]]` tables of the configuration
//! file and the `<file>.kimquy.toml` sidecar beside a file, which lies over
//! its folder's settings.

use std::path::{Path, PathBuf};

use kimquy_catalog::{CatalogId, CompressionCodec, License, PublisherParams, SourceRef};
use kimquy_erasure::CodingParams;
use toml::{Table, Value};

use super::declared::Declaration;
use crate::{BLOCK_SIZES, NodeError, parse_block_size, parse_license, parse_source};

/// Suffix of a file's sidecar.
pub const SIDECAR_SUFFIX: &str = ".kimquy.toml";

/// What happens to a published version of a file that the folder no
/// longer holds, because the file left the folder or its content changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retire {
  /// It stays in the catalog, and holders keep it.
  Keep,
  /// A tombstone removes it from the catalog.
  Unpublish,
}

/// A publish folder: files under `path` enter `catalog`, signed and licensed.
#[derive(Debug, Clone, PartialEq)]
pub struct PublishFolder {
  /// The folder, as an absolute path.
  pub path: PathBuf,
  /// The catalog its files enter, which this node publishes.
  pub catalog: CatalogId,
  /// The folder of the catalog its files go to, with `/` between names;
  /// empty for the top folder.
  pub into: String,
  /// Settings for every file that its sidecar does not override.
  pub defaults: FileSettings,
  /// What happens to a published file that leaves the folder.
  pub on_delete: Retire,
  /// What happens to the earlier version of a file whose content changes.
  pub on_change: Retire,
}

impl PublishFolder {
  /// The path in the catalog of the file at `name` in the folder.
  pub(super) fn path_in_catalog(&self, name: &str) -> String {
    if self.into.is_empty() {
      name.into()
    } else {
      format!("{}/{name}", self.into)
    }
  }
}

/// How one file is published. Unset fields fall back to the folder's, then
/// to the catalog's.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FileSettings {
  /// License id; see [`parse_license`].
  pub license: Option<String>,
  /// Why a `public-domain` work is in the public domain.
  pub basis: Option<String>,
  /// Where a `public-domain` claim holds.
  pub jurisdictions: Option<Vec<String>>,
  /// Credit text the license requires.
  pub attribution: Option<String>,
  /// Title, for search; the file name when unset.
  pub title: Option<String>,
  /// External sources of the same file, as `scheme=identifier`.
  pub sources: Option<Vec<String>>,
  /// Coding, compression, healing and torrent parameters.
  pub encoding: PublisherParams,
}

impl FileSettings {
  /// These settings, with each one they leave unset taken from `base`.
  pub fn over(&self, base: &Self) -> Self {
    Self {
      license: self.license.clone().or_else(|| base.license.clone()),
      basis: self.basis.clone().or_else(|| base.basis.clone()),
      jurisdictions: self
        .jurisdictions
        .clone()
        .or_else(|| base.jurisdictions.clone()),
      attribution: self
        .attribution
        .clone()
        .or_else(|| base.attribution.clone()),
      title: self.title.clone().or_else(|| base.title.clone()),
      sources: self.sources.clone().or_else(|| base.sources.clone()),
      encoding: self.encoding.over(&base.encoding),
    }
  }

  /// The settings that describe a work, as the keys of a sidecar.
  pub(super) fn description(&self) -> Table {
    let text = |value: &Option<String>| value.clone().map(Value::String);
    let list = |value: &Option<Vec<String>>| {
      let items = value.clone()?.into_iter().map(Value::String);
      Some(Value::Array(items.collect()))
    };
    [
      ("license", text(&self.license)),
      ("basis", text(&self.basis)),
      ("jurisdictions", list(&self.jurisdictions)),
      ("attribution", text(&self.attribution)),
      ("title", text(&self.title)),
      ("sources", list(&self.sources)),
    ]
    .into_iter()
    .filter_map(|(key, value)| Some((key.to_string(), value?)))
    .collect()
  }

  /// The license, or `None` while the file has none and stays pending.
  pub fn license(&self) -> Result<Option<License>, NodeError> {
    let Some(id) = &self.license else {
      return Ok(None);
    };
    parse_license(
      id,
      self.basis.clone(),
      self.jurisdictions.clone().unwrap_or_default(),
    )
    .map(Some)
  }

  /// The external sources.
  pub fn sources(&self) -> Result<Vec<SourceRef>, NodeError> {
    self
      .sources
      .iter()
      .flatten()
      .map(|s| parse_source(s))
      .collect()
  }
}

/// Reads the `[[folder]]` array of the configuration file.
pub(crate) fn read_folders(value: Value) -> Result<Vec<PublishFolder>, NodeError> {
  let Value::Array(tables) = value else {
    return Err(invalid("folder", "[[folder]] tables"));
  };
  let mut folders: Vec<PublishFolder> = Vec::new();
  for table in tables {
    let Value::Table(mut table) = table else {
      return Err(invalid("folder", "[[folder]] tables"));
    };
    let path = match table.remove("path") {
      Some(Value::String(path)) => expand_home(&path)?,
      _ => return Err(invalid("folder.path", "the folder's path")),
    };
    let catalog: CatalogId = match table.remove("catalog") {
      Some(Value::String(id)) => id.parse()?,
      _ => return Err(invalid("folder.catalog", "the CatalogID its files enter")),
    };
    let into = take_text(&mut table, "into")?.unwrap_or_default();
    let into = into.trim_matches('/').to_string();
    let is_plain = |part: &str| !matches!(part, "" | "." | "..") && !part.contains(['\\', '\0']);
    if !into.is_empty() && !into.split('/').all(is_plain) {
      return Err(invalid(
        "folder.into",
        "a path inside the catalog, with / between names",
      ));
    }
    let on_delete = read_retire(&mut table, "on_delete")?;
    let on_change = read_retire(&mut table, "on_change")?;
    let license = take_text(&mut table, "default_license")?;
    let mut defaults = read_settings(table, "folder", &["title", "sources"])?;
    defaults.license = license;
    if let Some(other) = folders
      .iter()
      .find(|f| f.path.starts_with(&path) || path.starts_with(&f.path))
    {
      return Err(NodeError::Config(format!(
        "publish folders {} and {} overlap; a file belongs to one folder",
        other.path.display(),
        path.display()
      )));
    }
    folders.push(PublishFolder {
      path,
      catalog,
      into,
      defaults,
      on_delete,
      on_change,
    });
  }
  Ok(folders)
}

fn read_retire(table: &mut Table, key: &str) -> Result<Retire, NodeError> {
  match table.remove(key) {
    None => Ok(Retire::Keep),
    Some(Value::String(word)) if word == "keep" => Ok(Retire::Keep),
    Some(Value::String(word)) if word == "unpublish" => Ok(Retire::Unpublish),
    Some(_) => Err(invalid(
      &format!("folder.{key}"),
      "\"keep\" or \"unpublish\"",
    )),
  }
}

/// Whether `file` has a sidecar, `<file>.kimquy.toml`.
pub(super) fn has_sidecar(file: &Path) -> bool {
  sidecar_of(file).is_file()
}

pub(super) fn sidecar_of(file: &Path) -> PathBuf {
  let mut name = file.as_os_str().to_owned();
  name.push(SIDECAR_SUFFIX);
  name.into()
}

/// Reads the sidecar of a file, if it has one. A sidecar without a license
/// takes the one of `kept`, the file's earlier declaration.
pub(super) fn read_sidecar(
  file: &Path,
  kept: Option<&Declaration>,
) -> Result<Option<Declaration>, NodeError> {
  let sidecar = sidecar_of(file);
  let mut table: Table = match std::fs::read_to_string(&sidecar) {
    Ok(text) => text
      .parse()
      .map_err(|e| NodeError::Config(format!("{}: {e}", sidecar.display())))?,
    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
    Err(e) => return Err(e.into()),
  };
  if let Some(kept) = kept.filter(|_| !table.contains_key("license")) {
    for key in ["license", "basis", "jurisdictions"] {
      if let (Some(value), false) = (kept.table.get(key), table.contains_key(key)) {
        table.insert(key.into(), value.clone());
      }
    }
  }
  Declaration::read(table)
    .map(Some)
    .map_err(|e| NodeError::Config(format!("{}: {e}", sidecar.display())))
}

/// Reads the settings keys of `table`, refusing any other key and the keys
/// in `refused`. `place` prefixes key names in errors.
pub(super) fn read_settings(
  mut table: Table,
  place: &str,
  refused: &[&str],
) -> Result<FileSettings, NodeError> {
  let name = |key: &str| {
    if place.is_empty() {
      key.to_string()
    } else {
      format!("{place}.{key}")
    }
  };
  let mut settings = FileSettings {
    license: take_text(&mut table, "license")?,
    basis: take_text(&mut table, "basis")?,
    jurisdictions: take_list(&mut table, "jurisdictions")?,
    attribution: take_text(&mut table, "attribution")?,
    title: take_text(&mut table, "title")?,
    sources: take_list(&mut table, "sources")?,
    encoding: PublisherParams::default(),
  };
  if let Some(coding) = take_table(&mut table, "coding")? {
    let mut coding = coding;
    let data = take_count(&mut coding, "data")?;
    let parity = take_count(&mut coding, "parity")?;
    settings.encoding.block_size = take_text(&mut coding, "block_size")?
      .map(|text| {
        parse_block_size(&text).ok_or_else(|| invalid(&name("coding.block_size"), BLOCK_SIZES))
      })
      .transpose()?;
    no_more(&coding, &name("coding"))?;
    settings.encoding.coding = match (data, parity) {
      (None, None) => None,
      (Some(data), Some(parity)) => Some(
        CodingParams::new(data, parity)
          .map_err(|e| NodeError::Config(format!("{}: {e}", name("coding"))))?,
      ),
      _ => return Err(invalid(&name("coding"), "both data and parity")),
    };
  }
  if let Some(mut compression) = take_table(&mut table, "compression")? {
    settings.encoding.compression_codec = match take_text(&mut compression, "codec")?.as_deref() {
      None => None,
      Some("auto") => Some(CompressionCodec::Auto),
      Some("none") => Some(CompressionCodec::None),
      Some("zstd") => Some(CompressionCodec::Zstd),
      Some(_) => {
        return Err(invalid(
          &name("compression.codec"),
          "\"auto\", \"none\" or \"zstd\"",
        ));
      }
    };
    settings.encoding.compression_level =
      take_count(&mut compression, "level")?.map(|level| i32::try_from(level).unwrap_or(i32::MAX));
    settings.encoding.compression_min_saving = take_count(&mut compression, "min_saving")?
      .map(|saving| u8::try_from(saving).unwrap_or(u8::MAX));
    no_more(&compression, &name("compression"))?;
  }
  if let Some(mut healing) = take_table(&mut table, "healing")? {
    settings.encoding.healing_threshold = take_count(&mut healing, "threshold")?
      .map(|threshold| u16::try_from(threshold).unwrap_or(u16::MAX));
    no_more(&healing, &name("healing"))?;
  }
  if let Some(mut bittorrent) = take_table(&mut table, "bittorrent")? {
    settings.encoding.create_torrent = match bittorrent.remove("create_torrent") {
      None => None,
      Some(Value::Boolean(create)) => Some(create),
      Some(_) => {
        return Err(invalid(&name("bittorrent.create_torrent"), "true or false"));
      }
    };
    no_more(&bittorrent, &name("bittorrent"))?;
  }
  for key in refused {
    let set = match *key {
      "title" => settings.title.is_some(),
      "sources" => settings.sources.is_some(),
      _ => false,
    };
    if set {
      return Err(NodeError::Config(format!(
        "{} is set per file, in its sidecar",
        name(key)
      )));
    }
  }
  no_more(&table, place)?;
  Ok(settings)
}

fn take_text(table: &mut Table, key: &str) -> Result<Option<String>, NodeError> {
  match table.remove(key) {
    None => Ok(None),
    Some(Value::String(text)) => Ok(Some(text)),
    Some(_) => Err(invalid(key, "text")),
  }
}

fn take_list(table: &mut Table, key: &str) -> Result<Option<Vec<String>>, NodeError> {
  match table.remove(key) {
    None => Ok(None),
    Some(Value::Array(items)) => items
      .into_iter()
      .map(|item| match item {
        Value::String(text) => Ok(text),
        _ => Err(invalid(key, "a list of text")),
      })
      .collect::<Result<Vec<_>, _>>()
      .map(Some),
    Some(_) => Err(invalid(key, "a list of text")),
  }
}

fn take_table(table: &mut Table, key: &str) -> Result<Option<Table>, NodeError> {
  match table.remove(key) {
    None => Ok(None),
    Some(Value::Table(inner)) => Ok(Some(inner)),
    Some(_) => Err(invalid(key, "a table")),
  }
}

fn take_count(table: &mut Table, key: &str) -> Result<Option<usize>, NodeError> {
  match table.remove(key) {
    None => Ok(None),
    Some(Value::Integer(n)) => usize::try_from(n)
      .map(Some)
      .map_err(|_| invalid(key, "a whole number")),
    Some(_) => Err(invalid(key, "a whole number")),
  }
}

fn no_more(table: &Table, place: &str) -> Result<(), NodeError> {
  match table.keys().next() {
    None => Ok(()),
    Some(key) if place.is_empty() => Err(NodeError::Config(format!("unknown key {key}"))),
    Some(key) => Err(NodeError::Config(format!("unknown key {place}.{key}"))),
  }
}

fn invalid(key: &str, expected: &str) -> NodeError {
  NodeError::Config(format!("{key} must be {expected}"))
}

/// An absolute path from one written in the configuration, where `~` stands
/// for the home folder.
pub(crate) fn expand_home(path: &str) -> Result<PathBuf, NodeError> {
  let expanded = match path.strip_prefix('~') {
    Some(rest) if rest.is_empty() || rest.starts_with('/') => {
      let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .ok_or_else(|| NodeError::Config("folder.path uses ~ but no home folder is set".into()))?;
      PathBuf::from(home).join(rest.trim_start_matches('/'))
    }
    _ => PathBuf::from(path),
  };
  if !expanded.is_absolute() {
    return Err(invalid(
      "folder.path",
      "an absolute path or one starting with ~",
    ));
  }
  Ok(expanded)
}
