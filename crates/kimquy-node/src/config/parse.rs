//! Reading option values from the parsed TOML of a configuration file.

use std::collections::BTreeMap;
use std::net::SocketAddr;

use kimquy_catalog::BlockChoice;
use kimquy_content::BlockSize;
use toml::{Table, Value as Toml};

use super::Value;
use super::options::{Kind, spec};
use crate::NodeError;

/// Reads the options of `table`, whose keys may be nested (`[storage] quota`
/// or `storage.quota`), into `values`.
/// Which table of the configuration file options come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TableKind {
  Global,
  Catalog,
  File,
}

pub(super) fn read_options(
  values: &mut BTreeMap<String, Value>,
  prefix: &str,
  table: Table,
  table_kind: TableKind,
) -> Result<(), NodeError> {
  for (key, value) in table {
    let name = if prefix.is_empty() {
      key
    } else {
      format!("{prefix}.{key}")
    };
    if let Toml::Table(inner) = value {
      read_options(values, &name, inner, table_kind)?;
      continue;
    }
    let spec = spec(&name).ok_or_else(|| config_error(format!("unknown option {name}")))?;
    match table_kind {
      TableKind::Catalog if !spec.catalog => {
        return Err(config_error(format!(
          "{name} is set for the whole node, not per catalog"
        )));
      }
      TableKind::File if !spec.file => {
        return Err(config_error(format!("{name} is not set per file")));
      }
      _ => {}
    }
    let value = read_value(&name, spec.kind, value)?;
    values.insert(name, value);
  }
  Ok(())
}

fn read_value(name: &str, kind: Kind, value: Toml) -> Result<Value, NodeError> {
  let wrong = |expected: &str| config_error(format!("{name} must be {expected}"));
  Ok(match (kind, value) {
    (Kind::Word(words), Toml::String(word)) if words.contains(&word.as_str()) => Value::Text(word),
    (Kind::Name, Toml::String(name)) => {
      kimquy_net::profile::check_name(&name).map_err(|e| wrong(&format!("a name: {e}")))?;
      Value::Text(name)
    }
    (Kind::Name, _) => return Err(wrong("a name")),
    (Kind::Word(words), _) => return Err(wrong(&format!("one of {words:?}"))),
    (Kind::SocketAddr, Toml::String(addr)) if addr.parse::<SocketAddr>().is_ok() => {
      Value::Text(addr)
    }
    (Kind::SocketAddr, _) => return Err(wrong("an address and port, such as \"0.0.0.0:4433\"")),
    (Kind::List, Toml::Array(items)) => Value::List(
      items
        .into_iter()
        .map(|item| match item {
          Toml::String(text) => Ok(text),
          _ => Err(wrong("a list of text")),
        })
        .collect::<Result<_, _>>()?,
    ),
    (Kind::List, _) => return Err(wrong("a list of text")),
    (Kind::Count, Toml::Integer(n)) if n >= 1 => Value::Number(n as u64),
    (Kind::Count, _) => return Err(wrong("a whole number of at least 1")),
    (Kind::Size, Toml::Integer(n)) if n >= 0 => Value::Number(n as u64),
    (Kind::Size, Toml::String(text)) => {
      Value::Number(parse_size(&text).ok_or_else(|| wrong("a size, such as \"500 GiB\""))?)
    }
    (Kind::Size, _) => return Err(wrong("a size, such as \"500 GiB\"")),
    (Kind::Seconds, Toml::Integer(n)) if n >= 0 => Value::Number(n as u64),
    (Kind::Seconds, _) => return Err(wrong("a whole number of seconds")),
    (Kind::File | Kind::Folder, Toml::String(path)) if !path.trim().is_empty() => Value::Text(path),
    (Kind::File, _) => return Err(wrong("the path of a file")),
    (Kind::Folder, _) => return Err(wrong("the path of a folder")),
    (Kind::Proxy, Toml::String(url)) if kimquy_sources::HttpSource::through(&url).is_ok() => {
      Value::Text(url)
    }
    (Kind::Proxy, _) => {
      return Err(wrong(
        "socks5h://<host>:<port> or http://<host>:<port>, a proxy that looks up host names itself",
      ));
    }
    (Kind::Url, Toml::String(url)) if kimquy_sources::is_web_address(&url) => Value::Text(url),
    (Kind::Url, _) => {
      return Err(wrong("an address that starts with https:// or http://"));
    }
    (Kind::Flag, Toml::Boolean(on)) => Value::Flag(on),
    (Kind::Flag, _) => return Err(wrong("true or false")),
  })
}

/// The values [`parse_block_size`] takes, for messages.
pub const BLOCK_SIZES: &str = "\"auto\", or 1, 2, 4, 8 or 16 MiB, such as \"8 MiB\"";

/// A `coding.block_size`: `auto` or a size.
pub fn parse_block_size(text: &str) -> Option<BlockChoice> {
  if text.trim() == "auto" {
    return Some(BlockChoice::Auto);
  }
  BlockSize::new(parse_size(text)?).map(BlockChoice::Fixed)
}

/// Reads a size such as `500 GiB`, `2 TB` or `1048576`.
pub fn parse_size(text: &str) -> Option<u64> {
  let text = text.trim();
  let split = text
    .find(|c: char| !c.is_ascii_digit())
    .unwrap_or(text.len());
  let number: u64 = text[..split].parse().ok()?;
  let unit: u64 = match text[split..].trim() {
    "" | "B" => 1,
    "KB" => 1000,
    "MB" => 1000_u64.pow(2),
    "GB" => 1000_u64.pow(3),
    "TB" => 1000_u64.pow(4),
    "KiB" => 1 << 10,
    "MiB" => 1 << 20,
    "GiB" => 1 << 30,
    "TiB" => 1 << 40,
    _ => return None,
  };
  number.checked_mul(unit)
}

pub(super) fn config_error(message: String) -> NodeError {
  NodeError::Config(message)
}
