//! What each option is for, read from the comments of `config/kimquy.toml`,
//! the example configuration that lists every option. The comments there are
//! the one description of the options, so the interface and the file never
//! say different things.

use std::collections::HashMap;
use std::sync::LazyLock;

use super::options::{Kind, PLUGIN, spec};

pub(super) const EXAMPLE: &str = include_str!("../../../../config/kimquy.toml");

/// The plugin name the example configuration uses for a source plugin.
const EXAMPLE_PLUGIN: &str = "x-example";

static ABOUT: LazyLock<HashMap<String, String>> = LazyLock::new(|| read_about(EXAMPLE));

/// What an operator needs to set an option.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionInfo {
  /// The kind of value: `word`, `address`, `list`, `count`, `size`,
  /// `seconds`, `flag`, `file`, `folder`, `proxy` or `url`.
  pub kind: &'static str,
  /// The values a `word` option takes; empty for other kinds.
  pub choices: &'static [&'static str],
  /// What the option is for.
  pub about: Option<&'static str>,
  /// When a changed value takes effect.
  pub applies: super::Applies,
  /// Whether it is changed on the node's machine alone.
  pub on_machine: bool,
}

/// The kind and description of the option `name`, which may name a plugin.
pub fn option_info(name: &str) -> Option<OptionInfo> {
  let spec = spec(name)?;
  let (kind, choices) = match spec.kind {
    Kind::Word(choices) => ("word", choices),
    Kind::Name => ("text", &[][..]),
    Kind::SocketAddr => ("address", &[][..]),
    Kind::List => ("list", &[][..]),
    Kind::Count => ("count", &[][..]),
    Kind::Size => ("size", &[][..]),
    Kind::Seconds => ("seconds", &[][..]),
    Kind::Flag => ("flag", &[][..]),
    Kind::File => ("file", &[][..]),
    Kind::Folder => ("folder", &[][..]),
    Kind::Proxy => ("proxy", &[][..]),
    Kind::Url => ("url", &[][..]),
  };
  Some(OptionInfo {
    kind,
    choices,
    about: ABOUT.get(spec.name).map(String::as_str),
    applies: spec.applies,
    on_machine: spec.on_machine(),
  })
}

/// The description of each option in `example`, by option name: the comment
/// block above it, which options right below share, or else the comment above
/// its table or the table it belongs to.
fn read_about(example: &str) -> HashMap<String, String> {
  let mut about = HashMap::new();
  let mut tables: HashMap<String, String> = HashMap::new();
  let mut table = String::new();
  let mut comment: Vec<&str> = Vec::new();
  let mut block = String::new();
  for line in example.lines().map(str::trim) {
    if line.is_empty() {
      comment.clear();
      block.clear();
      continue;
    }
    if let Some(text) = line.strip_prefix("# ") {
      if !block.is_empty() {
        block.clear();
      }
      comment.push(text);
      continue;
    }
    let bare = line.trim_start_matches('#');
    if bare.starts_with('[') {
      // Folder and catalog tables hold no options of their own.
      if bare.starts_with("[[") || bare.starts_with("[catalog") {
        break;
      }
      table = bare
        .trim_matches(['[', ']'])
        .replace(EXAMPLE_PLUGIN, PLUGIN);
      if !comment.is_empty() {
        tables.insert(table.clone(), comment.join(" "));
      }
      comment.clear();
      block.clear();
      continue;
    }
    let Some((key, _)) = bare.split_once(" = ") else {
      continue;
    };
    if !comment.is_empty() {
      block = comment.join(" ");
      comment.clear();
    }
    let name = format!("{table}.{}", key.trim());
    let text = if block.is_empty() {
      enclosing(&tables, &table).unwrap_or_default()
    } else {
      block.clone()
    };
    if !text.is_empty() {
      about.entry(name).or_insert(text);
    }
  }
  about
}

/// The comment of `table` or of the nearest table it is part of.
fn enclosing(tables: &HashMap<String, String>, table: &str) -> Option<String> {
  let mut name = table;
  loop {
    if let Some(text) = tables.get(name) {
      return Some(text.clone());
    }
    name = name.rsplit_once('.')?.0;
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::config::OPTIONS;

  #[test]
  fn every_option_has_a_description() {
    for option in OPTIONS {
      let name = option.name.replace(PLUGIN, EXAMPLE_PLUGIN);
      let info = option_info(&name);
      assert!(
        info.as_ref().and_then(|i| i.about).is_some(),
        "{} has no description in config/kimquy.toml",
        option.name
      );
    }
  }
}
