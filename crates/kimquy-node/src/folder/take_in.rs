//! Puts files that arrived from elsewhere into a publish folder, when the
//! publisher asks for it. Nothing that is in the folder is replaced.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use kimquy_content::ContentId;

use super::declare::{declaration, inside};
use super::declared::Declaration;
use super::{FileSettings, PublishFolder, PublishFolders, SIDECAR_SUFFIX, relative_name, stamp};
use crate::{Arrived, NodeError, lock};

impl PublishFolders {
  /// Moves each of `files` to its path inside the publish folder at `path`,
  /// with `/` between names. With `settings`, that is what they are published
  /// under; it is declared before the files appear, so no scan finds them
  /// without it. A file whose content the folder has already is left out, and
  /// what keeps one file out leaves the others alone.
  pub fn take_in(
    &self,
    path: &Path,
    files: &[(PathBuf, String)],
    settings: Option<&FileSettings>,
  ) -> Result<Vec<Result<Arrived, NodeError>>, NodeError> {
    let (folder, root) = self.folder_at(path)?;
    let declared = settings.map(declaration).transpose()?;
    Ok(
      files
        .iter()
        .map(|(from, name)| self.take_one(&folder, &root, from, name, declared.as_ref()))
        .collect(),
    )
  }

  fn take_one(
    &self,
    folder: &PublishFolder,
    root: &Path,
    from: &Path,
    name: &str,
    declared: Option<&Declaration>,
  ) -> Result<Arrived, NodeError> {
    self.publisher.check_running()?;
    let to = inside(root, name)?;
    if name.is_empty() || name.split('/').any(|part| part.starts_with('.')) {
      return Err(NodeError::Refused(format!(
        "{name} has a hidden name, which is not published"
      )));
    }
    // A publish folder may contain the store, whose files are the node's own.
    if fs::canonicalize(&self.store_folder).is_ok_and(|store| to.starts_with(store)) {
      return Err(NodeError::Refused(format!(
        "{name} is in the store folder, which the node alone changes"
      )));
    }
    let parent = make_folders(root, name)?;
    let content = ContentId::of_file(from)?;
    if fs::symlink_metadata(&to).is_ok() {
      // The same file may arrive again after an answer was lost.
      if !to.is_file() || ContentId::of_file(&to)? != content {
        return Err(taken(name));
      }
      fs::remove_file(from)?;
      return Ok(Arrived::There(name.into()));
    }
    if let Some(there) = self.place_of(root, content)? {
      fs::remove_file(from)?;
      return Ok(Arrived::There(there));
    }
    if let Some(declared) = declared.filter(|_| !name.ends_with(SIDECAR_SUFFIX)) {
      let size = fs::metadata(from)?.len();
      self
        .declarations
        .keep(folder.catalog, content, size, declared.clone(), true)?;
    }
    place(from, &parent, &to).map_err(|e| match e.kind() {
      io::ErrorKind::AlreadyExists => taken(name),
      _ => NodeError::from(e),
    })?;
    // The next scan and listings know the file without reading it again.
    let at = stamp(&to)?;
    lock(&self.hashes).insert(to, (at, content));
    Ok(Arrived::Placed)
  }

  /// Where the publish folder `root` has a file with this content, as far as
  /// the node read it.
  fn place_of(&self, root: &Path, content: ContentId) -> Result<Option<String>, NodeError> {
    let linked = self.linked()?.into_iter();
    let linked = linked
      .filter(|link| link.content == content)
      .map(|link| (link.path, (link.size, link.mtime)));
    let hashed: Vec<_> = lock(&self.hashes)
      .iter()
      .filter(|(_, (_, known))| *known == content)
      .map(|(path, (at, _))| (path.clone(), *at))
      .collect();
    Ok(
      linked
        .chain(hashed)
        .find(|(path, at)| path.starts_with(root) && stamp(path).is_ok_and(|now| now == *at))
        .map(|(path, _)| relative_name(root, &path)),
    )
  }
}

fn taken(name: &str) -> NodeError {
  NodeError::Refused(format!("another file is at {name} in the folder"))
}

/// The folder of the file at `name` in `root`, made when it is missing. A
/// symbolic link on the way would lead out of the publish folder.
pub(super) fn make_folders(root: &Path, name: &str) -> Result<PathBuf, NodeError> {
  let mut at = root.to_path_buf();
  let folders = name.rsplit_once('/').map_or("", |(folders, _)| folders);
  for part in folders.split('/').filter(|part| !part.is_empty()) {
    at.push(part);
    match fs::symlink_metadata(&at) {
      Ok(there) if there.is_dir() => {}
      Ok(_) => return Err(taken(name)),
      Err(e) if e.kind() == io::ErrorKind::NotFound => fs::create_dir(&at)?,
      Err(e) => return Err(e.into()),
    }
  }
  Ok(at)
}

/// Moves `from` to `to` in the folder `parent` whole, and fails when
/// something is there.
pub(super) fn place(from: &Path, parent: &Path, to: &Path) -> io::Result<()> {
  // A link, unlike a rename, never takes the place of a file.
  match fs::hard_link(from, to) {
    Ok(()) => return fs::remove_file(from),
    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Err(e),
    Err(_) => {}
  }
  // Another drive, or one without links: the copy has a hidden name, which
  // scans leave out, until it is whole.
  let mut hidden = std::ffi::OsString::from(".");
  hidden.push(to.file_name().unwrap_or_default());
  hidden.push(".kimquy-new");
  let copy = parent.join(hidden);
  let placed = fs::copy(from, &copy).and_then(|_| {
    if fs::symlink_metadata(to).is_ok() {
      return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(&copy, to)
  });
  if placed.is_err() {
    let _ = fs::remove_file(&copy);
  }
  placed?;
  fs::remove_file(from)
}
