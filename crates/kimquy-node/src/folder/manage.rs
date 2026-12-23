//! Shows and changes the files under the [`FileRoots`] for the person who
//! runs the node. What the store knows of a file goes with it: its license,
//! and the place it is served from.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use kimquy_catalog::{Branch, CatalogId, License};
use kimquy_content::ContentId;
use kimquy_store::LinkedFile;

use super::declared::{Declaration, folder_key};
use super::roots::{FileRoots, check_name, refused};
use super::settings::{read_sidecar, sidecar_of};
use super::shift::{is_respelled, is_taken, remove, shift};
use super::take_in::{make_folders, place};
use super::{
  FileInfo, FileSettings, Known, PublishFolder, PublishFolders, file_name, relative_name, stamp,
  walk,
};
use crate::{Arrived, NodeError, lock};

/// Most folders and files of one [`FilesPage`].
const PAGE: usize = 1_000;

/// What a folder holds, one page at a time.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FilesPage {
  /// The folders in it, by name; they come before the files.
  pub folders: Vec<FoundFolder>,
  /// The files in it, by name.
  pub files: Vec<FoundFile>,
  /// Whether more follow.
  pub more: bool,
}

/// A folder on the node's machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundFolder {
  /// Its name.
  pub name: String,
  /// When something in it last changed, in Unix seconds.
  pub changed: Option<u64>,
}

/// A file on the node's machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundFile {
  /// Its name.
  pub name: String,
  /// Its size in bytes.
  pub size: u64,
  /// When it last changed, in Unix seconds.
  pub changed: Option<u64>,
  /// Its ContentID, when the node serves it from here for a catalog.
  pub content: Option<ContentId>,
}

/// How much is in files and folders, with everything below them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Measured {
  /// How many files.
  pub files: u64,
  /// How many folders.
  pub folders: u64,
  /// The size of the files together.
  pub bytes: u64,
  /// How many of the files the node serves from here for a catalog.
  pub published: u64,
}

/// A publish folder with the path the system knows it by.
struct Home {
  folder: PublishFolder,
  root: PathBuf,
  /// The declarations of folders in its catalog.
  declared: BTreeMap<String, Declaration>,
}

impl Home {
  /// The settings of a file at `path` that has none of its own.
  fn covering(&self, path: &Path) -> FileSettings {
    let declared = path
      .ancestors()
      .skip(1)
      .find_map(|folder| self.declared.get(&folder_key(folder)));
    declared.map_or_else(
      || self.folder.defaults.clone(),
      |declared| declared.settings.over(&self.folder.defaults),
    )
  }

  /// `declared` with what this publish folder adds to it.
  fn whole(&self, declared: &Declaration) -> Result<Declaration, NodeError> {
    let mut table = declared.settings.over(&self.folder.defaults).description();
    table.extend(declared.table.clone());
    Declaration::read(table)
  }
}

/// What the store knows of the files that leave a publish folder.
struct Leaving<'a> {
  from: &'a Home,
  to: &'a Home,
  links: HashMap<PathBuf, LinkedFile>,
  /// The sizes of the files with a declaration.
  sizes: HashSet<u64>,
  branch: Branch,
}

/// Declarations of folders that go with them: where each is and will be.
#[derive(Default)]
struct FolderKeys {
  old: Option<(CatalogId, Vec<String>)>,
  new: Option<(CatalogId, Vec<String>)>,
}

impl PublishFolders {
  /// What the folder at `path` below `root` holds, after the first `skip`
  /// folders and files.
  pub fn list(
    &self,
    roots: &FileRoots,
    root: &Path,
    path: &str,
    skip: u64,
  ) -> Result<FilesPage, NodeError> {
    let folder = roots.find(root, path)?;
    let mut names = Vec::new();
    for entry in fs::read_dir(&folder)? {
      let entry = entry?;
      let kind = entry.file_type()?;
      // A name that is not Unicode cannot travel as text.
      let Ok(name) = entry.file_name().into_string() else {
        continue;
      };
      let shown = kind.is_dir() || kind.is_file();
      if shown && check_name(&name).is_ok() && !roots.is_kept(&entry.path()) {
        names.push((kind.is_file(), name));
      }
    }
    names.sort_by_cached_key(|(is_file, name)| (*is_file, name.to_lowercase(), name.clone()));
    let skip = usize::try_from(skip).unwrap_or(usize::MAX);
    let mut page = FilesPage {
      more: names.len().saturating_sub(skip) > PAGE,
      ..FilesPage::default()
    };
    let links = self.links()?;
    for (is_file, name) in names.into_iter().skip(skip).take(PAGE) {
      let at = folder.join(&name);
      let found = fs::symlink_metadata(&at).ok();
      let changed = found.as_ref().and_then(|found| found.modified().ok());
      let changed = changed
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .map(|since| since.as_secs());
      if !is_file {
        page.folders.push(FoundFolder { name, changed });
        continue;
      }
      let link = links.get(&at);
      page.files.push(FoundFile {
        name,
        size: found.map_or(0, |found| found.len()),
        changed,
        content: link.filter(|link| is_as_linked(link)).map(|l| l.content),
      });
    }
    Ok(page)
  }

  /// How much is in the files and folders `paths` below `root`, hidden names
  /// included.
  pub fn measure(
    &self,
    roots: &FileRoots,
    root: &Path,
    paths: &[String],
  ) -> Result<Measured, NodeError> {
    let links = self.links()?;
    let mut measured = Measured::default();
    for path in paths {
      let top = roots.find(root, path)?;
      let mut waiting = vec![top.clone()];
      while let Some(at) = waiting.pop() {
        self.publisher.check_running()?;
        let found = fs::symlink_metadata(&at)?;
        if !found.is_dir() {
          measured.files += 1;
          measured.bytes += found.len();
          continue;
        }
        measured.folders += 1;
        for entry in fs::read_dir(&at)? {
          waiting.push(entry?.path());
        }
      }
      let served = links.values().filter(|link| link.path.starts_with(&top));
      measured.published += served.filter(|link| is_as_linked(link)).count() as u64;
    }
    Ok(measured)
  }

  /// Makes the folder at `path` below `root`.
  pub fn make_folder(&self, roots: &FileRoots, root: &Path, path: &str) -> Result<(), NodeError> {
    let (at, there) = roots.look(root, path)?;
    if there {
      return Err(in_the_way(&at));
    }
    fs::create_dir(&at).map_err(|e| told(e, &at))
  }

  /// Gives the file or folder at `path` below `root` another name.
  pub fn rename(
    &self,
    roots: &FileRoots,
    root: &Path,
    path: &str,
    name: &str,
  ) -> Result<(), NodeError> {
    let from = roots.find(root, path)?;
    check_name(name)?;
    self.relocate(roots, &from, &from.with_file_name(name))
  }

  /// Moves the files and folders `paths` below `root` into the folder at
  /// `to`, a path below another root or the same one. What keeps one where it
  /// is leaves the others alone.
  pub fn move_files(
    &self,
    roots: &FileRoots,
    root: &Path,
    paths: &[String],
    to: (&Path, &str),
  ) -> Result<Vec<Result<(), NodeError>>, NodeError> {
    let folder = roots.find(to.0, to.1)?;
    if !folder.is_dir() {
      return Err(refused(format!("{} is not a folder", folder.display())));
    }
    let one = |path: &String| {
      let from = roots.find(root, path)?;
      if folder.starts_with(&from) {
        return Err(refused(format!("{path} cannot go into itself")));
      }
      self.relocate(roots, &from, &folder.join(file_name(&from)))
    };
    Ok(paths.iter().map(one).collect())
  }

  /// Deletes the files and folders `paths` below `root` for good.
  pub fn delete_files(
    &self,
    roots: &FileRoots,
    root: &Path,
    paths: &[String],
  ) -> Vec<Result<(), NodeError>> {
    let one = |path: &String| {
      self.publisher.check_running()?;
      let at = roots.find(root, path)?;
      roots.check_movable(&at)?;
      let sidecar = Some(sidecar_of(&at)).filter(|sidecar| at.is_file() && is_taken(sidecar));
      remove(&at)?;
      if let Some(sidecar) = sidecar {
        remove(&sidecar)?;
      }
      // A folder made at this path later is another one.
      if let Some(home) = self.home_of(&at)? {
        self.drop_folders(home.folder.catalog, &keys_below(&home.declared, &at))?;
      }
      lock(&self.hashes).retain(|file, _| !file.starts_with(&at));
      Ok(())
    };
    paths.iter().map(one).collect()
  }

  /// Moves each of `files`, which arrived for this, to its path below `root`,
  /// with `/` between names. Nothing there is replaced, and what keeps one
  /// file out leaves the others alone.
  pub fn put_files(
    &self,
    roots: &FileRoots,
    root: &Path,
    files: &[(PathBuf, String)],
  ) -> Vec<Result<Arrived, NodeError>> {
    let one = |(from, name): &(PathBuf, String)| {
      self.publisher.check_running()?;
      let (to, there) = roots.look(root, name)?;
      if there {
        // The same file may arrive again after an answer was lost.
        if !to.is_file() || ContentId::of_file(&to)? != ContentId::of_file(from)? {
          return Err(in_the_way(&to));
        }
        fs::remove_file(from)?;
        return Ok(Arrived::There(name.clone()));
      }
      let parent = make_folders(&roots.root(root)?, name)?;
      place(from, &parent, &to).map_err(|e| told(e, &to))?;
      Ok(Arrived::Placed)
    };
    files.iter().map(one).collect()
  }

  /// Moves a file, with its sidecar, or a folder from `from` to `to`.
  fn relocate(&self, roots: &FileRoots, from: &Path, to: &Path) -> Result<(), NodeError> {
    self.publisher.check_running()?;
    roots.check_movable(from)?;
    let is_folder = from.is_dir();
    let (sidecar, new_sidecar) = (sidecar_of(from), sidecar_of(to));
    let has_sidecar = !is_folder && is_taken(&sidecar);
    if is_taken(to) && !is_respelled(from, to) {
      return Err(in_the_way(to));
    }
    // A sidecar left at the new place would give the file another license.
    if !is_folder && is_taken(&new_sidecar) && !is_respelled(&sidecar, &new_sidecar) {
      return Err(in_the_way(&new_sidecar));
    }
    let keys = self.carry(from, to, is_folder)?;
    let check = || {
      let running = self.publisher.check_running();
      running.map_err(|e| io::Error::other(e.to_string()))
    };
    let moved = shift(from, to, &check).and_then(|()| {
      if has_sidecar {
        shift(&sidecar, &new_sidecar, &check).inspect_err(|_| {
          let _ = shift(to, from, &check);
        })?;
      }
      Ok(())
    });
    if let Err(e) = moved {
      // What was declared for the new place goes with it.
      if let Some((catalog, new)) = keys.new.filter(|_| !is_taken(to)) {
        self.drop_folders(catalog, &new)?;
      }
      return Err(told(e, to));
    }
    if let Some((catalog, old)) = keys.old {
      self.drop_folders(catalog, &old)?;
    }
    let mut hashes = lock(&self.hashes);
    let below: Vec<PathBuf> = hashes
      .keys()
      .filter(|file| file.starts_with(from))
      .cloned()
      .collect();
    for file in below {
      if let Some(known) = hashes.remove(&file) {
        hashes.insert(moved_path(&file, from, to), known);
      }
    }
    drop(hashes);
    let (left, entered) = (self.home_of(from)?, self.home_of(to)?);
    if let (Some(left), Some(entered)) = (left, entered)
      && left.folder.path == entered.folder.path
    {
      // One that enters another publish folder leaves this one, whose next
      // scan retires it.
      let links = self.store.move_links(from, to);
      links.map_err(|e| NodeError::Unavailable(e.to_string()))?;
    }
    Ok(())
  }

  /// Has what moves from `from` to `to` keep the license it has, before it
  /// moves: declarations of folders are copied to their new paths, and files
  /// and folders that took the license of a folder around them get it as
  /// their own where the new place would give another.
  fn carry(&self, from: &Path, to: &Path, is_folder: bool) -> Result<FolderKeys, NodeError> {
    let mut keys = FolderKeys::default();
    let Some(old) = self.home_of(from)? else {
      return Ok(keys);
    };
    let below = keys_below(&old.declared, from);
    keys.old = Some((old.folder.catalog, below.clone()));
    let Some(new) = self.home_of(to)? else {
      return Ok(keys);
    };
    let is_elsewhere = old.folder.path != new.folder.path;
    let covered = old.covering(from);
    let is_covered = old.declared.contains_key(&folder_key(from)) || covered.license.is_some();
    if !is_folder || is_elsewhere || !is_covered {
      let leaving = Leaving {
        from: &old,
        to: &new,
        links: self.links()?,
        sizes: self.declarations.sizes(old.folder.catalog)?,
        branch: self.publisher.branch(old.folder.catalog)?,
      };
      if is_folder {
        let files = walk::files(&old.root, &self.store_folder)?;
        for file in files.iter().filter(|file| file.starts_with(from)) {
          self.publisher.check_running()?;
          self.carry_file(&leaving, file, &moved_path(file, from, to), true)?;
        }
      } else {
        self.carry_file(&leaving, from, to, false)?;
      }
    }
    if !is_folder {
      return Ok(keys);
    }
    let mut declared: Vec<(String, Declaration)> = Vec::new();
    for key in below {
      let path = moved_path(Path::new(&key), from, to);
      let own = &old.declared[&key];
      let own = if is_elsewhere {
        old.whole(own)?
      } else {
        own.clone()
      };
      declared.push((folder_key(&path), own));
    }
    let own_key = folder_key(to);
    if covered.license.is_some()
      && !declared.iter().any(|(key, _)| *key == own_key)
      && covered.description() != new.covering(to).description()
    {
      declared.push((own_key, Declaration::read(covered.description())?));
    }
    let new_keys = declared.iter().map(|(key, _)| key.clone()).collect();
    keys.new = Some((new.folder.catalog, new_keys));
    if keys
      .old
      .as_ref()
      .is_some_and(|(catalog, _)| *catalog == new.folder.catalog)
      && let Some((_, old)) = &mut keys.old
    {
      // A folder that only changes the letters of its name may keep its key.
      old.retain(|key| !declared.iter().any(|(new, _)| new == key));
    }
    self
      .declarations
      .change_folders(new.folder.catalog, |folders| folders.extend(declared))?;
    Ok(keys)
  }

  /// Has the file at `file` keep its license at `to`. With `in_folder`, the
  /// folder that moves brings along what its files take from folders.
  fn carry_file(
    &self,
    leaving: &Leaving<'_>,
    file: &Path,
    to: &Path,
    in_folder: bool,
  ) -> Result<(), NodeError> {
    let (old, new) = (leaving.from, leaving.to);
    // One that cannot be read gives no license here or there.
    let Ok(sidecar) = read_sidecar(file, None) else {
      return Ok(());
    };
    let at = stamp(file)?;
    let link = leaving.links.get(file);
    let written = || refused(format!("{} is still being written", file.display()));
    let content = match self.known_content(file, at, link, &leaving.sizes, true)? {
      Known::Is(content) => Some(content),
      Known::New => None,
      Known::Unread => return Err(written()),
    };
    if let Some(content) = content
      && let Some(own) = self.declarations.file(old.folder.catalog, &content)?
    {
      if old.folder.path != new.folder.path {
        let is_same = old.folder.catalog == new.folder.catalog;
        let own = old.whole(&own)?;
        self
          .declarations
          .keep(new.folder.catalog, content, at.0, own, is_same)?;
      }
      return Ok(());
    }
    let has_sidecar = sidecar.is_some();
    if sidecar.is_some_and(|sidecar| sidecar.settings.license.is_some()) {
      return Ok(());
    }
    let settings = |home: &Home, path: &Path| {
      if has_sidecar {
        home.folder.defaults.clone()
      } else {
        home.covering(path)
      }
    };
    let mut before = settings(old, file);
    if before.license.is_some() {
      if in_folder && !has_sidecar {
        return Ok(());
      }
    } else {
      // A file without a license may be listed with one all the same.
      let name = old.folder.path_in_catalog(&relative_name(&old.root, file));
      let Some(listed) = link
        .filter(|link| (link.size, link.mtime) == at)
        .and_then(|link| self.listed(&leaving.branch, link.content, &name))
      else {
        return Ok(());
      };
      before = settings_of(&listed, file);
    }
    if before.description() == settings(new, to).description() {
      return Ok(());
    }
    let content = self.hash(file, at)?.ok_or_else(written)?;
    let own = Declaration::read(before.description())?;
    self
      .declarations
      .keep(new.folder.catalog, content, at.0, own, false)
  }

  /// The publish folder that `at` is in.
  fn home_of(&self, at: &Path) -> Result<Option<Home>, NodeError> {
    for folder in self.folders() {
      let Ok(root) = fs::canonicalize(&folder.path) else {
        continue;
      };
      if at != root && at.starts_with(&root) {
        let declared = self.declarations.folders(folder.catalog)?;
        return Ok(Some(Home {
          folder,
          root,
          declared,
        }));
      }
    }
    Ok(None)
  }

  fn drop_folders(&self, catalog: CatalogId, keys: &[String]) -> Result<(), NodeError> {
    self.declarations.change_folders(catalog, |folders| {
      folders.retain(|key, _| !keys.contains(key))
    })
  }

  /// The files the store serves from where they are, by path.
  fn links(&self) -> Result<HashMap<PathBuf, LinkedFile>, NodeError> {
    let links = self.linked()?.into_iter();
    Ok(links.map(|link| (link.path.clone(), link)).collect())
  }
}

/// Whether the file of `link` is as it was when it was published.
fn is_as_linked(link: &LinkedFile) -> bool {
  stamp(&link.path).is_ok_and(|now| now == (link.size, link.mtime))
}

/// The keys of the folder at `at` and of those below it.
fn keys_below(declared: &BTreeMap<String, Declaration>, at: &Path) -> Vec<String> {
  let below = declared.keys().filter(|key| Path::new(key).starts_with(at));
  below.cloned().collect()
}

/// Where `path`, which is `from` or below it, is once `from` is at `to`.
fn moved_path(path: &Path, from: &Path, to: &Path) -> PathBuf {
  match path.strip_prefix(from) {
    Ok(rest) if !rest.as_os_str().is_empty() => to.join(rest),
    _ => to.to_path_buf(),
  }
}

/// The settings that publish `file` as the catalog lists it.
fn settings_of(listed: &FileInfo, file: &Path) -> FileSettings {
  let (basis, jurisdictions) = match &listed.license {
    License::PublicDomain {
      basis,
      jurisdictions,
    } => {
      let everywhere = || vec!["*".to_string()];
      let codes = jurisdictions.codes().map_or_else(everywhere, <[_]>::to_vec);
      (Some(basis.clone()), Some(codes))
    }
    _ => (None, None),
  };
  FileSettings {
    license: Some(listed.license.id().into()),
    basis,
    jurisdictions,
    attribution: listed.attribution.clone(),
    title: Some(listed.title.clone()).filter(|title| *title != file_name(file)),
    ..FileSettings::default()
  }
}

fn in_the_way(at: &Path) -> NodeError {
  refused(format!("something else is at {}", at.display()))
}

/// Says what is in the way when that is what went wrong.
fn told(e: io::Error, at: &Path) -> NodeError {
  match e.kind() {
    io::ErrorKind::AlreadyExists => in_the_way(at),
    _ => e.into(),
  }
}
