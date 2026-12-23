//! What the publisher declares about files and folders of publish folders,
//! kept in the store so that the publisher's folders hold only the
//! publisher's files. A file's declaration goes with its ContentID and so
//! follows the file wherever it moves; a folder's goes with its absolute path
//! and covers every file under it that has none of its own.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use kimquy_catalog::CatalogId;
use kimquy_content::{ContentId, replace_file};
use toml::{Table, Value};

use super::settings::{FileSettings, read_settings};
use crate::{NodeError, lock};

/// The folder in the store that holds the declarations of each catalog.
const DECLARED_FOLDER: &str = "declared";
/// The declarations of the folders of a catalog.
const FOLDERS_FILE: &str = "folders.toml";

/// What the declaration of the folder at `path`, an absolute path, is kept
/// under.
pub(super) fn folder_key(path: &Path) -> String {
  path.to_string_lossy().into_owned()
}

/// A declaration, as written and as read.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Declaration {
  /// The keys of a sidecar.
  pub table: Table,
  /// What they say.
  pub settings: FileSettings,
}

impl Declaration {
  pub fn read(table: Table) -> Result<Self, NodeError> {
    let settings = read_settings(table.clone(), "", &[])?;
    Ok(Self { table, settings })
  }
}

#[derive(Default)]
struct OfCatalog {
  /// Each file's declaration, with the file's size.
  files: HashMap<ContentId, (u64, Declaration)>,
  folders: BTreeMap<String, Declaration>,
}

/// The declarations of a node, read from the store once.
pub(super) struct Declarations {
  folder: PathBuf,
  catalogs: Mutex<HashMap<CatalogId, OfCatalog>>,
}

impl Declarations {
  pub fn new(store_folder: &Path) -> Self {
    Self {
      folder: store_folder.join(DECLARED_FOLDER),
      catalogs: Mutex::default(),
    }
  }

  /// The declaration of a file.
  pub fn file(
    &self,
    catalog: CatalogId,
    content: &ContentId,
  ) -> Result<Option<Declaration>, NodeError> {
    self.with(catalog, |of| {
      Ok(of.files.get(content).map(|(_, declared)| declared.clone()))
    })
  }

  /// The sizes of the files with a declaration, which tell most other files
  /// apart without reading them.
  pub fn sizes(&self, catalog: CatalogId) -> Result<HashSet<u64>, NodeError> {
    self.with(catalog, |of| {
      Ok(of.files.values().map(|(size, _)| *size).collect())
    })
  }

  /// The declarations of folders, by [`folder_key`].
  pub fn folders(&self, catalog: CatalogId) -> Result<BTreeMap<String, Declaration>, NodeError> {
    self.with(catalog, |of| Ok(of.folders.clone()))
  }

  /// Keeps the declaration of a file of `size` bytes. One that is there
  /// already stays unless `replace` is set.
  pub fn keep(
    &self,
    catalog: CatalogId,
    content: ContentId,
    size: u64,
    declared: Declaration,
    replace: bool,
  ) -> Result<(), NodeError> {
    let path = self.file_path(catalog, &content);
    self.with(catalog, |of| {
      if !replace && of.files.contains_key(&content) {
        return Ok(());
      }
      let file = Table::from_iter([
        (
          "size".into(),
          Value::Integer(i64::try_from(size).unwrap_or(i64::MAX)),
        ),
        ("settings".into(), Value::Table(declared.table.clone())),
      ]);
      replace_file(&path, file.to_string().as_bytes())?;
      of.files.insert(content, (size, declared));
      Ok(())
    })
  }

  /// Drops the declaration of a file, and tells whether there was one.
  pub fn forget(&self, catalog: CatalogId, content: &ContentId) -> Result<bool, NodeError> {
    let path = self.file_path(catalog, content);
    self.with(catalog, |of| {
      if !of.files.contains_key(content) {
        return Ok(false);
      }
      match fs::remove_file(&path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
      }
      of.files.remove(content);
      Ok(true)
    })
  }

  /// Changes the declarations of the catalog's folders.
  pub fn change_folders(
    &self,
    catalog: CatalogId,
    change: impl FnOnce(&mut BTreeMap<String, Declaration>),
  ) -> Result<(), NodeError> {
    let path = self.of(catalog).join(FOLDERS_FILE);
    self.with(catalog, |of| {
      let mut folders = of.folders.clone();
      change(&mut folders);
      if folders == of.folders {
        return Ok(());
      }
      let tables: Table = folders
        .iter()
        .map(|(name, declared)| (name.clone(), Value::Table(declared.table.clone())))
        .collect();
      replace_file(&path, tables.to_string().as_bytes())?;
      of.folders = folders;
      Ok(())
    })
  }

  fn of(&self, catalog: CatalogId) -> PathBuf {
    self.folder.join(catalog.to_string())
  }

  fn file_path(&self, catalog: CatalogId, content: &ContentId) -> PathBuf {
    self.of(catalog).join(format!("{content}.toml"))
  }

  /// Runs `f` on the declarations of `catalog`, read from the store when it
  /// is the first to ask.
  fn with<T>(
    &self,
    catalog: CatalogId,
    f: impl FnOnce(&mut OfCatalog) -> Result<T, NodeError>,
  ) -> Result<T, NodeError> {
    let mut catalogs = lock(&self.catalogs);
    let of = match catalogs.entry(catalog) {
      std::collections::hash_map::Entry::Occupied(read) => read.into_mut(),
      std::collections::hash_map::Entry::Vacant(unread) => {
        unread.insert(OfCatalog::read(&self.of(catalog))?)
      }
    };
    f(of)
  }
}

impl OfCatalog {
  /// Reads the declarations in `folder`. One that cannot be read is an
  /// error, since a file published without it could get another license.
  fn read(folder: &Path) -> Result<Self, NodeError> {
    let mut of = Self::default();
    let entries = match fs::read_dir(folder) {
      Ok(entries) => entries,
      Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(of),
      Err(e) => return Err(e.into()),
    };
    for entry in entries {
      let path = entry?.path();
      let broken = |why: String| NodeError::Config(format!("{}: {why}", path.display()));
      if path.extension().is_none_or(|extension| extension != "toml") {
        continue;
      }
      let mut table: Table = fs::read_to_string(&path)?
        .parse()
        .map_err(|e: toml::de::Error| broken(e.to_string()))?;
      if path.file_name().is_some_and(|name| name == FOLDERS_FILE) {
        for (name, value) in table {
          let Value::Table(declared) = value else {
            return Err(broken(format!("{name} must be a table")));
          };
          let declared = Declaration::read(declared).map_err(|e| broken(e.to_string()))?;
          of.folders.insert(name, declared);
        }
        continue;
      }
      let content: ContentId = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .and_then(|stem| stem.parse().ok())
        .ok_or_else(|| broken("the name must be a ContentID".into()))?;
      let size = table
        .remove("size")
        .and_then(|size| size.as_integer())
        .and_then(|size| u64::try_from(size).ok());
      let (Some(size), Some(Value::Table(declared))) = (size, table.remove("settings")) else {
        return Err(broken("size and [settings] must be set".into()));
      };
      let declared = Declaration::read(declared).map_err(|e| broken(e.to_string()))?;
      of.files.insert(content, (size, declared));
    }
    Ok(of)
  }
}
