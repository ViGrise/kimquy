//! Which settings a file of a publish folder is published with: those of its
//! sidecar, then its declaration in the store, then those of the folder it is
//! in. A published file that moves keeps the license it had.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use kimquy_catalog::CatalogId;
use kimquy_content::ContentId;
use kimquy_store::LinkedFile;

use super::declared::{Declaration, Declarations};
use super::settings::read_sidecar;
use super::{FileSettings, PublishFolder, relative_name, stamp};
use crate::NodeError;

/// Where a file's settings come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettledBy {
  /// The sidecar beside the file.
  Sidecar,
  /// The file's own declaration.
  File,
  /// The declaration of the folder with this path in the catalog.
  Folder(String),
  /// The publish folder's settings.
  PublishFolder,
}

/// The settings of one file.
pub(super) struct Settled {
  pub settings: FileSettings,
  pub by: SettledBy,
  /// What the store is to keep as the file's declaration.
  pub keep: Option<Declaration>,
}

/// What a publish folder's files are settled with.
pub(super) struct Settling<'a> {
  root: &'a Path,
  catalog: CatalogId,
  defaults: &'a FileSettings,
  folders: BTreeMap<String, Declaration>,
  /// Published files that are no longer where they were.
  left: HashMap<ContentId, &'a LinkedFile>,
}

impl<'a> Settling<'a> {
  pub fn new(
    folder: &'a PublishFolder,
    root: &'a Path,
    folders: BTreeMap<String, Declaration>,
    files: &[PathBuf],
    here: &HashMap<&'a Path, &'a LinkedFile>,
  ) -> Self {
    let seen: HashSet<&Path> = files.iter().map(PathBuf::as_path).collect();
    let left = here.iter().filter(|(path, _)| !seen.contains(*path));
    Self {
      root,
      catalog: folder.catalog,
      defaults: &folder.defaults,
      folders,
      left: left.map(|(_, link)| (link.content, *link)).collect(),
    }
  }

  pub fn left(&self) -> impl Iterator<Item = &LinkedFile> {
    self.left.values().copied()
  }

  pub fn folders(&self) -> &BTreeMap<String, Declaration> {
    &self.folders
  }

  /// Gives a renamed folder the declaration it had under its earlier name,
  /// and returns those names. A renamed folder is gone, and one other folder
  /// has more of its published files than any other, unchanged and at the same
  /// places in it. `elsewhere` tells whether another publish folder of
  /// the catalog has a folder of that name.
  pub fn follow_renamed(
    &mut self,
    files: &[PathBuf],
    here: &HashMap<&Path, &LinkedFile>,
    elsewhere: impl Fn(&str) -> bool,
  ) -> Vec<(String, String)> {
    let gone: Vec<String> = self
      .folders
      .keys()
      .filter(|name| !self.root.join(name).is_dir() && !elsewhere(name))
      .cloned()
      .collect();
    if gone.is_empty() || self.left.is_empty() {
      return Vec::new();
    }
    let mut arrived: HashMap<&OsStr, Vec<&Path>> = HashMap::new();
    for file in files.iter().filter(|f| !here.contains_key(f.as_path())) {
      if let Some(name) = file.file_name() {
        arrived.entry(name).or_default().push(file);
      }
    }
    let mut renamed = Vec::new();
    for old in gone {
      let folder = self.root.join(&old);
      // How many of the folder's files each other folder has.
      let mut places: BTreeMap<String, usize> = BTreeMap::new();
      for link in self.left.values() {
        let Ok(inside) = link.path.strip_prefix(&folder) else {
          continue;
        };
        let same = inside.file_name().and_then(|name| arrived.get(name));
        for file in same.into_iter().flatten() {
          if file.ends_with(inside)
            && stamp(file).is_ok_and(|at| at == (link.size, link.mtime))
            && let Some(place) = file.ancestors().nth(inside.components().count())
            && place != self.root
          {
            *places.entry(relative_name(self.root, place)).or_default() += 1;
          }
        }
      }
      let most = places.values().copied().max();
      let mut places = places.into_iter().filter(|(_, files)| Some(*files) == most);
      if let (Some((new, _)), None) = (places.next(), places.next())
        && !self.folders.contains_key(&new)
      {
        renamed.push((old, new));
      }
    }
    for (old, new) in &renamed {
      if let Some(declared) = self.folders.remove(old) {
        self.folders.insert(new.clone(), declared);
      }
    }
    renamed
  }

  /// The settings of `file`, at `name` in the folder. `content` is its
  /// ContentID when the node knows it, and `link` what the node published
  /// from this path.
  pub fn settle(
    &self,
    declarations: &Declarations,
    file: &Path,
    name: &str,
    content: Option<ContentId>,
    link: Option<&LinkedFile>,
  ) -> Result<Settled, NodeError> {
    let own = |content| declarations.file(self.catalog, content);
    let settled = |declared: &Declaration, by, keep| Settled {
      settings: declared.settings.over(self.defaults),
      by,
      keep,
    };
    let kept = content.as_ref().map(own).transpose()?.flatten();
    if let Some(sidecar) = read_sidecar(file, kept.as_ref())? {
      let keep = (kept.as_ref() != Some(&sidecar)).then(|| sidecar.clone());
      return Ok(settled(&sidecar, SettledBy::Sidecar, keep));
    }
    if let Some(kept) = kept {
      return Ok(settled(&kept, SettledBy::File, None));
    }
    let (settings, by) = self.of_folder(name);
    let moved_from = content.and_then(|content| self.left.get(&content));
    if let Some(old) = moved_from {
      let (before, _) = self.of_folder(&relative_name(self.root, &old.path));
      if before.description() != settings.description() {
        let declared = Declaration::read(before.description())?;
        return Ok(settled(&declared, SettledBy::File, Some(declared.clone())));
      }
    } else if let Some(link) = link.filter(|link| Some(link.content) != content)
      && let Some(kept) = own(&link.content)?
    {
      // The file was edited where it is, and its declaration goes on.
      return Ok(settled(&kept, SettledBy::File, Some(kept.clone())));
    }
    Ok(Settled {
      settings,
      by,
      keep: None,
    })
  }

  /// The settings of a file at `name` that has none of its own: those of the
  /// nearest folder with a declaration, over the publish folder's.
  fn of_folder(&self, name: &str) -> (FileSettings, SettledBy) {
    let mut folder = name;
    while let Some((parent, _)) = folder.rsplit_once('/') {
      if let Some(declared) = self.folders.get(parent) {
        return (
          declared.settings.over(self.defaults),
          SettledBy::Folder(parent.into()),
        );
      }
      folder = parent;
    }
    (self.defaults.clone(), SettledBy::PublishFolder)
  }
}
