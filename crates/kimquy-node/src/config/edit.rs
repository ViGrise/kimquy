//! Changes to the configuration file that programs make for the operator.
//! The rest of the file stays as the operator wrote it, comments included,
//! and a change that leaves the configuration invalid is refused before the
//! file is touched. A running node reads the file at its next start.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use kimquy_catalog::CatalogId;
use kimquy_content::replace_file;
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, value};

use super::about::EXAMPLE;
use super::{NodeConfig, Value};
use crate::NodeError;
use crate::folder::settings::{FileSettings, expand_home};

/// One change to the configuration file.
#[derive(Debug, Clone)]
pub enum ConfigEdit {
  /// Subscribes to a catalog with this many bytes for it.
  Follow(CatalogId, u64),
  /// Removes the catalog's table, and with it the subscription.
  Unfollow(CatalogId),
  /// Sets an option for the whole node, or for one followed catalog.
  Set(Option<CatalogId>, String, Value),
  /// Publishes the files of a folder in a catalog of this node.
  AddFolder(PathBuf, CatalogId),
  /// Sets the folder of the catalog that the files of a publish folder go to;
  /// empty for the top folder.
  FolderInto(PathBuf, String),
  /// Sets the license, its reasons and the credit of a publish folder to what
  /// the settings say; what they leave out is removed.
  FolderLicense(PathBuf, FileSettings),
  /// Stops publishing from a folder.
  RemoveFolder(PathBuf),
}

/// The first configuration file of a node: the example, which shows every
/// option, with none of them set.
fn first_text() -> String {
  let lines = EXAMPLE.lines().map(|line| {
    // Packages open the port the example sets; any free one does elsewhere.
    let set = !line.is_empty() && !line.starts_with(['#', '[']);
    format!("{}{line}\n", if set { "#" } else { "" })
  });
  lines.collect()
}

/// The text of the file at `path` with `edits` made.
fn edited(path: &Path, edits: &[ConfigEdit]) -> Result<String, NodeError> {
  let mut document: DocumentMut = read(path)?
    .parse()
    .map_err(|e| NodeError::Config(format!("{}: {e}", path.display())))?;
  for edit in edits {
    apply(&mut document, edit)?;
  }
  Ok(document.to_string())
}

fn refused(message: String) -> NodeError {
  NodeError::Refused(message)
}

impl NodeConfig {
  /// Reads the configuration file at `path`; the defaults when there is none.
  pub fn load(path: &Path) -> Result<Self, NodeError> {
    let mut config = Self::parse(&read(path)?)
      .map_err(|e| NodeError::Config(format!("{}: {e}", path.display())))?;
    config.file = Some(path.to_path_buf());
    Ok(config)
  }

  /// Makes `edits` in the file at `path`, all or none, and returns the
  /// configuration it holds then.
  pub fn edit(path: &Path, edits: &[ConfigEdit]) -> Result<Self, NodeError> {
    Self::replace(path, &edited(path, edits)?)
  }

  /// What the file at `path` would hold with `edits` made, when the node
  /// would accept it. The file stays as it is.
  pub fn check_edits(path: &Path, edits: &[ConfigEdit]) -> Result<Self, NodeError> {
    Self::parse(&edited(path, edits)?)
  }

  /// Writes a first configuration file, which shows every option and sets
  /// none, when there is no file at `path`. Returns whether it did.
  pub fn write_first(path: &Path) -> Result<bool, NodeError> {
    if path.exists() {
      return Ok(false);
    }
    replace_file(path, first_text().as_bytes())?;
    Ok(true)
  }

  /// The text of the configuration file at `path`; that of a first file when
  /// there is none.
  pub fn text(path: &Path) -> Result<String, NodeError> {
    read(path)
  }

  /// Replaces the file at `path` with `text` when the node would accept it,
  /// and returns the configuration it holds then. The file changes whole or
  /// not at all.
  pub fn replace(path: &Path, text: &str) -> Result<Self, NodeError> {
    let config = Self::parse(text)?;
    replace_file(path, text.as_bytes())?;
    Ok(config)
  }
}

/// The text of the file at `path`, or of a first one, which sets nothing.
fn read(path: &Path) -> Result<String, NodeError> {
  match fs::read_to_string(path) {
    Ok(text) => Ok(text),
    Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(first_text()),
    Err(e) => Err(NodeError::Config(format!("{}: {e}", path.display()))),
  }
}

/// The table `name` of `parent`, added when there is none. `implicit` tables
/// print no header of their own.
fn table<'a>(
  parent: &'a mut Table,
  name: &str,
  implicit: bool,
) -> Result<&'a mut Table, NodeError> {
  let item = parent.entry(name).or_insert_with(|| {
    let mut table = Table::new();
    table.set_implicit(implicit);
    Item::Table(table)
  });
  item
    .as_table_mut()
    .ok_or_else(|| refused(format!("{name} is not a table in the configuration file")))
}

fn toml_value(option: &str, new: &Value) -> Result<Item, NodeError> {
  Ok(match new {
    Value::Text(text) => value(text),
    Value::Flag(on) => value(*on),
    Value::Number(number) => {
      let number = i64::try_from(*number).map_err(|_| refused(format!("{option} is too large")))?;
      value(number)
    }
    Value::List(items) => value(items.iter().collect::<toml_edit::Array>()),
    Value::None => Item::None,
  })
}

/// Sets `option` in `table`, where it may be written with dots
/// (`storage.quota = 0`) or in tables. [`Value::None`] removes it.
fn set(table: &mut Table, option: &str, new: &Value) -> Result<(), NodeError> {
  let mut names: Vec<&str> = option.split('.').collect();
  let Some(last) = names.pop() else {
    return Ok(());
  };
  let mut at: &mut dyn toml_edit::TableLike = table;
  for name in names {
    let item = at.entry(name).or_insert_with(|| {
      let mut inner = Table::new();
      inner.set_dotted(true);
      Item::Table(inner)
    });
    at = item
      .as_table_like_mut()
      .ok_or_else(|| refused(format!("{name} is not a table in the configuration file")))?;
  }
  match toml_value(option, new)? {
    Item::None => {
      at.remove(last);
    }
    new => {
      // The comment beside a value stays with it.
      let decor = at
        .get(last)
        .and_then(Item::as_value)
        .map(|v| v.decor().clone());
      at.insert(last, new);
      if let (Some(decor), Some(new)) = (decor, at.get_mut(last).and_then(Item::as_value_mut)) {
        *new.decor_mut() = decor;
      }
    }
  }
  Ok(())
}

fn followed<'a>(
  document: &'a mut DocumentMut,
  catalog: &CatalogId,
) -> Result<&'a mut Table, NodeError> {
  document
    .get_mut("catalog")
    .and_then(|catalogs| catalogs.get_mut(catalog.to_string()))
    .and_then(Item::as_table_mut)
    .ok_or_else(|| refused(format!("the configuration file does not follow {catalog}")))
}

fn folders(document: &mut DocumentMut) -> Result<&mut ArrayOfTables, NodeError> {
  document
    .entry("folder")
    .or_insert_with(|| Item::ArrayOfTables(ArrayOfTables::new()))
    .as_array_of_tables_mut()
    .ok_or_else(|| refused("folder is not [[folder]] tables in the configuration file".into()))
}

fn apply(document: &mut DocumentMut, edit: &ConfigEdit) -> Result<(), NodeError> {
  match edit {
    ConfigEdit::Follow(catalog, space) => {
      let catalogs = table(document, "catalog", true)?;
      let name = catalog.to_string();
      if catalogs.contains_key(&name) {
        return Err(refused(format!(
          "the configuration file already follows {catalog}; change its [catalog.\"{catalog}\"] table instead"
        )));
      }
      let followed = table(catalogs, &name, false)?;
      set(followed, "storage.quota", &Value::Number(*space))
    }
    ConfigEdit::Unfollow(catalog) => {
      followed(document, catalog)?;
      if let Some(catalogs) = document.get_mut("catalog").and_then(Item::as_table_mut) {
        catalogs.remove(&catalog.to_string());
      }
      Ok(())
    }
    ConfigEdit::Set(None, option, new) => {
      let (section, rest) = option
        .split_once('.')
        .ok_or_else(|| refused(format!("unknown option {option}")))?;
      set(table(document, section, false)?, rest, new)
    }
    ConfigEdit::Set(Some(catalog), option, new) => set(followed(document, catalog)?, option, new),
    ConfigEdit::AddFolder(path, catalog) => {
      let path = path
        .to_str()
        .ok_or_else(|| refused(format!("{} is not valid UTF-8", path.display())))?;
      let mut folder = Table::new();
      folder.insert("path", value(path));
      folder.insert("catalog", value(catalog.to_string()));
      folders(document)?.push(folder);
      Ok(())
    }
    ConfigEdit::FolderInto(path, into) => {
      let into = match into.trim_matches('/') {
        "" => Value::None,
        into => Value::Text(into.into()),
      };
      set(folder_at(document, path)?, "into", &into)
    }
    ConfigEdit::FolderLicense(path, settings) => {
      let folder = folder_at(document, path)?;
      let text = |value: &Option<String>| value.clone().map_or(Value::None, Value::Text);
      let codes = settings.jurisdictions.clone();
      for (key, new) in [
        ("default_license", text(&settings.license)),
        ("basis", text(&settings.basis)),
        ("jurisdictions", codes.map_or(Value::None, Value::List)),
        ("attribution", text(&settings.attribution)),
      ] {
        set(folder, key, &new)?;
      }
      Ok(())
    }
    ConfigEdit::RemoveFolder(path) => {
      let folders = folders(document)?;
      let before = folders.len();
      folders.retain(|folder| !is_folder(folder, path));
      if folders.len() == before {
        return Err(no_folder(path));
      }
      Ok(())
    }
  }
}

/// The table of the publish folder at `path`.
fn folder_at<'a>(document: &'a mut DocumentMut, path: &Path) -> Result<&'a mut Table, NodeError> {
  folders(document)?
    .iter_mut()
    .find(|folder| is_folder(folder, path))
    .ok_or_else(|| no_folder(path))
}

/// Whether the table `folder` is about the publish folder at `path`, which
/// the file may name with `~`.
fn is_folder(folder: &Table, path: &Path) -> bool {
  let written = folder.get("path").and_then(Item::as_str);
  written.is_some_and(|written| {
    Path::new(written) == path || expand_home(written).is_ok_and(|whole| whole == path)
  })
}

fn no_folder(path: &Path) -> NodeError {
  refused(format!("no publish folder is {}", path.display()))
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::Scope;

  type TestResult = Result<(), Box<dyn std::error::Error>>;

  #[test]
  fn a_first_file_shows_every_option_sets_none_and_takes_changes() -> TestResult {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("sub/kimquy.toml");
    assert!(NodeConfig::write_first(&path)?);
    assert!(
      !NodeConfig::write_first(&path)?,
      "a file that is there stays"
    );
    let set = |config: &NodeConfig| -> Result<Vec<String>, NodeError> {
      let shown = config.show(Scope::Global)?.into_iter();
      let set = shown.filter(|(_, _, origin)| *origin != crate::Origin::Default);
      Ok(set.map(|(name, ..)| name).collect())
    };
    assert_eq!(set(&NodeConfig::load(&path)?)?, Vec::<String>::new());
    assert!(fs::read_to_string(&path)?.contains("\n#bind = "));

    let keep = ConfigEdit::Set(None, "log.keep".into(), Value::Number(30));
    assert_eq!(set(&NodeConfig::edit(&path, &[keep])?)?, ["log.keep"]);
    assert!(fs::read_to_string(&path)?.contains("# How many of those files stay"));
    Ok(())
  }

  #[test]
  fn changes_keep_what_the_operator_wrote() -> TestResult {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("kimquy.toml");
    let (first, second) = (CatalogId([1; 32]), CatalogId([2; 32]));
    let publish = folder.path().join("publish");
    fs::write(&path, "# mine\n[serve]\npeer_rate = 10 # slow line\n")?;
    NodeConfig::edit(&path, &[ConfigEdit::Follow(first, 5)])?;

    let config = NodeConfig::edit(
      &path,
      &[
        ConfigEdit::Set(None, "serve.peer_rate".into(), Value::Number(20)),
        ConfigEdit::Set(None, "sources.http.enabled".into(), Value::Flag(false)),
        ConfigEdit::Set(
          Some(first),
          "storage.pin".into(),
          Value::Text("full".into()),
        ),
        ConfigEdit::Follow(second, 0),
        ConfigEdit::AddFolder(publish.clone(), first),
        ConfigEdit::FolderInto(publish.clone(), "/songs/".into()),
      ],
    )?;
    assert_eq!(config.subscriptions(), [first, second]);
    assert_eq!((config.quota(first)?, config.quota(second)?), (5, 0));
    assert!(config.pins_whole_files(Scope::Catalog(first))?);
    assert!(!config.source_enabled("http", Scope::Global)?);
    assert_eq!(config.folders().len(), 1);
    assert_eq!(config.folders()[0].into, "songs");
    let outside = ConfigEdit::FolderInto(publish.clone(), "a/../..".into());
    assert!(NodeConfig::edit(&path, &[outside]).is_err());
    let text = fs::read_to_string(&path)?;
    assert!(text.starts_with("# mine\n"), "{text}");
    assert!(text.contains("peer_rate = 20 # slow line"), "{text}");

    let credited = FileSettings {
      license: Some("CC-BY-4.0".into()),
      attribution: Some("Nguyễn Du".into()),
      ..FileSettings::default()
    };
    let licensed = ConfigEdit::FolderLicense(publish.clone(), credited.clone());
    let config = NodeConfig::edit(&path, &[licensed])?;
    assert_eq!(config.folders()[0].defaults, credited);

    let config = NodeConfig::edit(
      &path,
      &[
        ConfigEdit::Unfollow(second),
        ConfigEdit::RemoveFolder(publish),
        ConfigEdit::Set(None, "serve.peer_rate".into(), Value::None),
      ],
    )?;
    assert_eq!(config.subscriptions(), [first]);
    assert!(config.folders().is_empty());
    assert_eq!(
      config.get("serve.peer_rate", Scope::Global)?.0,
      Value::Number(0)
    );
    Ok(())
  }

  #[test]
  fn a_folder_written_with_a_tilde_is_removed_by_its_whole_path() -> TestResult {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("kimquy.toml");
    let catalog = CatalogId([1; 32]);
    fs::write(
      &path,
      format!("[[folder]]\npath = \"~/Books\"\ncatalog = \"{catalog}\"\n"),
    )?;
    let whole = NodeConfig::load(&path)?.folders()[0].path.clone();
    let other = ConfigEdit::RemoveFolder(whole.with_file_name("Music"));
    assert!(NodeConfig::edit(&path, &[other]).is_err());
    let left = NodeConfig::edit(&path, &[ConfigEdit::RemoveFolder(whole)])?;
    assert!(left.folders().is_empty());
    Ok(())
  }

  #[test]
  fn a_change_the_node_would_refuse_leaves_the_file_alone() -> TestResult {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("kimquy.toml");
    let catalog = CatalogId([1; 32]);
    NodeConfig::edit(&path, &[ConfigEdit::Follow(catalog, 5)])?;
    let before = fs::read_to_string(&path)?;
    let seeds_hidden = [
      ConfigEdit::Set(None, "network.public_network".into(), Value::Flag(false)),
      ConfigEdit::Set(
        None,
        "network.address".into(),
        Value::Text("relay-only".into()),
      ),
    ];
    assert!(
      NodeConfig::edit(&path, &seeds_hidden).is_err(),
      "no relay is named"
    );
    assert!(NodeConfig::edit(&path, &[ConfigEdit::Follow(catalog, 9)]).is_err());
    let unknown = ConfigEdit::Set(None, "serve.speed".into(), Value::Number(1));
    assert!(NodeConfig::edit(&path, &[unknown]).is_err());
    assert_eq!(fs::read_to_string(&path)?, before);
    Ok(())
  }

  #[test]
  fn a_file_the_node_would_refuse_is_not_written() -> TestResult {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("kimquy.toml");
    let first = "# kept\n[storage]\nquota = \"1 GiB\"\n";
    NodeConfig::replace(&path, first)?;
    for refused in [
      "[storage\nquota = 1",
      "[network]\npublic_network = false\naddress = \"relay-only\"\n",
    ] {
      assert!(
        NodeConfig::replace(&path, refused).is_err(),
        "accepted {refused}"
      );
      assert_eq!(fs::read_to_string(&path)?, first);
    }
    Ok(())
  }
}
