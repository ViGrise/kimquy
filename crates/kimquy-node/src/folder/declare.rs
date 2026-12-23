//! Declares licenses for files and folders of a publish folder, and lists
//! what each is published with.

use std::collections::{BTreeMap, HashMap};
use std::path::{Component, Path, PathBuf};

use kimquy_catalog::{CatalogId, PublisherParams};
use kimquy_store::LinkedFile;

use super::declared::{Declaration, folder_key};
use super::settings::has_sidecar;
use super::{
  FileSettings, Known, Names, PublishFolder, PublishFolders, SettledBy, relative_name, stamp, walk,
};
use crate::{NodeError, parallel};

/// Most folders, and most files, that one answer about a folder names.
const SHOWN: usize = 1_000;

/// What [`PublishFolders::declare`] changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Declared {
  /// Files whose own declaration changed.
  pub files: u64,
  /// Folders whose declaration changed.
  pub folders: u64,
  /// Files left alone, since the sidecar beside them counts.
  pub sidecars: Names,
}

/// What a folder inside a publish folder holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderInside {
  /// The license id of files that nothing else covers, which the publish
  /// folder's table in the configuration file sets.
  pub license: Option<String>,
  /// The folders in it, by name.
  pub folders: Vec<InnerFolder>,
  /// The files in it: those without a license first, then by name.
  pub files: Vec<FolderFile>,
  /// How many files below it have a declaration of their own or of a folder
  /// in between.
  pub own: u64,
  /// Folders and files past the most that one answer names.
  pub more: u64,
}

/// A folder inside a publish folder, with everything below it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InnerFolder {
  /// Its name.
  pub name: String,
  /// The license id declared for it.
  pub license: Option<String>,
  /// How many files are below it.
  pub files: u64,
  /// How many of those have no license.
  pub pending: u64,
  /// How many of those have a declaration of their own or of a folder in
  /// between, which counts more than the folder's.
  pub own: u64,
}

/// A file of a publish folder, with the license it is published under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderFile {
  /// Its name.
  pub name: String,
  /// The license id; `None` while it waits for one.
  pub license: Option<String>,
  /// What gives it the license.
  pub by: SettledBy,
}

impl PublishFolders {
  /// Declares `settings` for the files and folders `names` of the publish
  /// folder at `path`, or drops what was declared for them without
  /// `settings`. A folder's declaration covers every file under it, those
  /// added later too, except files with one of their own, which `replace`
  /// drops. The next scan publishes the files so.
  pub fn declare(
    &self,
    path: &Path,
    names: &[String],
    settings: Option<&FileSettings>,
    replace: bool,
  ) -> Result<Declared, NodeError> {
    let refused = |message: String| NodeError::Refused(message);
    let (folder, root) = self.folder_at(path)?;
    let declared = settings.map(declaration).transpose()?;
    let (mut folders, mut files) = (Vec::new(), Vec::new());
    for name in names {
      let at = inside(&root, name)?;
      if at.is_dir() {
        if name.is_empty() && declared.is_some() {
          return Err(refused(
            "the license of a whole publish folder is default_license in its [[folder]] table"
              .into(),
          ));
        }
        folders.push((name.clone(), at));
      } else if at.is_file() {
        files.push(at);
      } else {
        return Err(refused(format!(
          "{name} is not in {}",
          folder.path.display()
        )));
      }
    }
    if !folders.is_empty() && settings.is_some_and(|s| s.title.is_some() || s.sources.is_some()) {
      return Err(refused("a title and sources belong to one file".into()));
    }
    let mut changed = Declared::default();
    let mut own = Vec::new();
    for file in files {
      if has_sidecar(&file) {
        changed.sidecars.push(relative_name(&root, &file));
      } else {
        own.push(file);
      }
    }
    let hashed = parallel::map(self.publisher.threads(), &own, |file| {
      self.publisher.check_running()?;
      let at = stamp(file)?;
      let content = self.hash(file, at)?.ok_or_else(|| {
        refused(format!(
          "{} is still being written",
          relative_name(&root, file)
        ))
      })?;
      Ok::<_, NodeError>((content, at.0))
    });
    for hashed in hashed {
      let (content, size) = hashed?;
      match &declared {
        Some(declared) => {
          self
            .declarations
            .keep(folder.catalog, content, size, declared.clone(), true)?;
          changed.files += 1;
        }
        None => changed.files += u64::from(self.declarations.forget(folder.catalog, &content)?),
      }
    }
    self.declarations.change_folders(folder.catalog, |all| {
      for (name, at) in &folders {
        if replace {
          all.retain(|other, _| other == &folder_key(at) || !Path::new(other).starts_with(at));
        }
        match &declared {
          Some(declared) => {
            all.insert(folder_key(at), declared.clone());
            changed.folders += 1;
          }
          None => {
            // One above the publish folder covers all of it, too.
            let covers =
              |other: &str| name.is_empty() && at.starts_with(other) || other == folder_key(at);
            let before = all.len();
            all.retain(|other, _| !covers(other));
            changed.folders += (before - all.len()) as u64;
          }
        }
      }
    })?;
    if replace && !folders.is_empty() {
      changed.files += self.forget_below(folder.catalog, &root, &folders)?;
    }
    Ok(changed)
  }

  /// Drops the declarations of the files under `folders`.
  fn forget_below(
    &self,
    catalog: CatalogId,
    root: &Path,
    folders: &[(String, PathBuf)],
  ) -> Result<u64, NodeError> {
    let sizes = self.declarations.sizes(catalog)?;
    let linked = self.linked()?;
    let files: Vec<PathBuf> = walk::files(root, &self.store_folder)?
      .into_iter()
      .filter(|file| {
        let is_inside = folders.iter().any(|(_, at)| file.starts_with(at));
        is_inside && !has_sidecar(file)
      })
      .collect();
    let by_path: HashMap<&Path, &LinkedFile> =
      linked.iter().map(|l| (l.path.as_path(), l)).collect();
    let known = parallel::map(self.publisher.threads(), &files, |file| {
      let link = by_path.get(file.as_path()).copied();
      self.known_content(file, stamp(file)?, link, &sizes, true)
    });
    let mut dropped = 0;
    for known in known {
      if let Known::Is(content) = known? {
        dropped += u64::from(self.declarations.forget(catalog, &content)?);
      }
    }
    Ok(dropped)
  }

  /// What the folder `name` of the publish folder at `path` holds, with the
  /// license each file is published under; an empty name is the whole
  /// publish folder.
  pub fn inside(&self, path: &Path, name: &str) -> Result<FolderInside, NodeError> {
    let (folder, root) = self.folder_at(path)?;
    let top = inside(&root, name)?;
    let linked = self.linked()?;
    let here: HashMap<&Path, &LinkedFile> = linked
      .iter()
      .filter(|l| l.path.starts_with(&root))
      .map(|l| (l.path.as_path(), l))
      .collect();
    let files = walk::files(&root, &self.store_folder)?;
    let branch = self.publisher.branch(folder.catalog)?;
    let settling = self.settling(&folder, &root, &files, &linked, false)?;
    let sizes = self.known_sizes(folder.catalog, &settling, &branch)?;
    let mut found = FolderInside {
      license: folder.defaults.license.clone(),
      ..FolderInside::default()
    };
    let mut folders: BTreeMap<String, InnerFolder> = BTreeMap::new();
    for file in files.iter().filter(|file| file.starts_with(&top)) {
      let full = relative_name(&root, file);
      let link = here.get(file.as_path()).copied();
      let content = match self.known_content(file, stamp(file)?, link, &sizes, false)? {
        Known::Is(content) => Some(content),
        Known::New | Known::Unread => None,
      };
      // A sidecar that cannot be read gives the file no license.
      let settled = settling.settle(&self.declarations, file, content, link);
      let (license, by) = match settled {
        Ok(settled) => (settled.settings.license, settled.by),
        Err(_) => (None, SettledBy::Sidecar),
      };
      let license = license.or_else(|| {
        let listed = self.listed(&branch, content?, &folder.path_in_catalog(&full))?;
        Some(listed.license.id().to_string())
      });
      let is_own = |folder: &str| match &by {
        SettledBy::File => true,
        SettledBy::Folder(declared) => is_below(declared, folder),
        SettledBy::Sidecar | SettledBy::PublishFolder => false,
      };
      found.own += u64::from(is_own(name));
      let below = relative_name(&top, file);
      let Some((first, _)) = below.split_once('/') else {
        found.files.push(FolderFile {
          name: below,
          license,
          by,
        });
        continue;
      };
      let own = is_own(&path_in(name, first));
      let inner = folders.entry(first.into()).or_default();
      inner.files += 1;
      inner.pending += u64::from(license.is_none());
      inner.own += u64::from(own);
    }
    for (first, mut inner) in folders {
      inner.license = settling
        .folder(&top.join(&first))
        .and_then(|declared| declared.settings.license.clone());
      inner.name = first;
      found.folders.push(inner);
    }
    found
      .files
      .sort_by(|a, b| (a.license.is_some(), &a.name).cmp(&(b.license.is_some(), &b.name)));
    let past = |all: usize| all.saturating_sub(SHOWN) as u64;
    found.more = past(found.folders.len()) + past(found.files.len());
    found.folders.truncate(SHOWN);
    found.files.truncate(SHOWN);
    Ok(found)
  }

  /// The publish folder at `path`, with the path the system knows it by.
  pub(super) fn folder_at(&self, path: &Path) -> Result<(PublishFolder, PathBuf), NodeError> {
    let folder = self
      .folders()
      .into_iter()
      .find(|folder| folder.path == path)
      .ok_or_else(|| NodeError::Refused(format!("no publish folder is {}", path.display())))?;
    let root = std::fs::canonicalize(&folder.path).map_err(|e| {
      NodeError::Unavailable(format!("{} cannot be opened: {e}", folder.path.display()))
    })?;
    Ok((folder, root))
  }
}

/// The declaration that says what `settings` do.
pub(super) fn declaration(settings: &FileSettings) -> Result<Declaration, NodeError> {
  let refused = |message: &str| Err(NodeError::Refused(message.into()));
  if settings.license()?.is_none() {
    return refused("a declaration needs a license");
  }
  settings.sources()?;
  if settings.encoding != PublisherParams::default() {
    return refused("coding, compression and healing are set in the [[folder]] table or a sidecar");
  }
  Declaration::read(settings.description())
}

/// The path of `name`, a path with `/` between names, inside `root`.
pub(super) fn inside(root: &Path, name: &str) -> Result<PathBuf, NodeError> {
  let plain = Path::new(name)
    .components()
    .all(|part| matches!(part, Component::Normal(_)));
  let at = if name.is_empty() {
    root.to_path_buf()
  } else {
    root.join(name)
  };
  // The path is a key of the declaration, so it is written in one way only.
  if !plain || relative_name(root, &at) != name {
    return Err(NodeError::Refused(format!(
      "{name} is not a path inside the publish folder"
    )));
  }
  Ok(at)
}

/// The path of `name` in the folder `folder`; the empty path is the top.
fn path_in(folder: &str, name: &str) -> String {
  if folder.is_empty() {
    name.into()
  } else {
    format!("{folder}/{name}")
  }
}

/// Whether the path `name` is below the folder `folder`; everything is below
/// the empty path.
fn is_below(name: &str, folder: &str) -> bool {
  (folder.is_empty() && !name.is_empty())
    || name
      .strip_prefix(folder)
      .is_some_and(|rest| rest.starts_with('/'))
}
