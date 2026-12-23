//! The files under the folders of the node's machine that its operator named:
//! shown, sent to the person, and changed through the node, so that licenses
//! go along.

use std::collections::HashSet;
use std::path::PathBuf;

use kimquy_node::{Catalogs, FileRoots, NodeError, Reply, Request, Retire, SIDECAR_SUFFIX};
use serde_json::{Value as Json, json};

use crate::api::{path, unexpected};
use crate::call::FolderBelow;
use crate::{Api, ApiError};

/// Paths in one request to the node, whose names fit in it.
const AT_ONCE: usize = 100;

impl Api {
  /// The file at `path` below `root`, one of the folders the interface shows.
  pub fn folder_file(&self, root: &str, path: &str) -> Result<PathBuf, ApiError> {
    Ok(self.roots()?.file(&self::path(root)?, path)?)
  }

  pub(crate) fn roots(&self) -> Result<FileRoots, NodeError> {
    FileRoots::of(&self.config()?, &self.places.store)
  }

  pub(crate) fn file_roots(&self) -> Result<Json, ApiError> {
    let (config, roots) = (self.config()?, self.roots()?);
    let catalogs = Catalogs::open(&self.places.store)?;
    let shown = roots.all().iter().map(|root| {
      let folder = config.folders().iter().find(|f| f.path == *root);
      let publishes = folder.map(|folder| {
        let head = catalogs.head(&folder.catalog).ok().flatten();
        let name = head.and_then(|head| Some(head.verify().ok()?.0.header.name));
        json!({
          "catalog": folder.catalog.to_string(),
          "name": name,
          "into": folder.into,
          "onDelete": match folder.on_delete {
            Retire::Keep => "keep",
            Retire::Unpublish => "unpublish",
          },
        })
      });
      json!({
        "path": root.to_string_lossy(),
        "publishes": publishes,
        "error": roots.root(root).err().map(|e| e.to_string()),
      })
    });
    Ok(shown.collect())
  }

  pub(crate) fn list_files(&self, root: &str, at: String, skip: u64) -> Result<Json, ApiError> {
    let request = Request::ListFiles {
      root: path(root)?,
      path: at,
      skip,
    };
    let Reply::FilesPage(page) = self.ask(&request)? else {
      return Err(unexpected());
    };
    let folders = page
      .folders
      .iter()
      .map(|folder| json!({ "name": folder.name, "changed": folder.changed }));
    let files = page.files.iter().map(|file| {
      json!({
        "name": file.name,
        "size": file.size,
        "changed": file.changed,
        "content": file.content.map(|content| content.to_string()),
      })
    });
    let shown = (page.folders.len() + page.files.len()) as u64;
    Ok(json!({
      "folders": folders.collect::<Vec<_>>(),
      "files": files.collect::<Vec<_>>(),
      "next": page.more.then(|| skip.saturating_add(shown)),
    }))
  }

  pub(crate) fn make_folder(&self, root: &str, at: String) -> Result<Json, ApiError> {
    let root = path(root)?;
    self.change_file(&Request::MakeFolder { root, path: at })
  }

  pub(crate) fn rename_file(&self, root: &str, at: String, name: String) -> Result<Json, ApiError> {
    self.change_file(&Request::RenameFile {
      root: path(root)?,
      path: at,
      name,
    })
  }

  pub(crate) fn measure_files(&self, root: &str, paths: Vec<String>) -> Result<Json, ApiError> {
    let root = path(root)?;
    let (mut files, mut folders, mut bytes, mut published) = (0, 0, 0, 0);
    for paths in paths.chunks(AT_ONCE) {
      let request = Request::MeasureFiles {
        root: root.clone(),
        paths: paths.to_vec(),
      };
      let Reply::Measured(measured) = self.ask(&request)? else {
        return Err(unexpected());
      };
      files += measured.files;
      folders += measured.folders;
      bytes += measured.bytes;
      published += measured.published;
    }
    Ok(json!({ "files": files, "folders": folders, "bytes": bytes, "published": published }))
  }

  pub(crate) fn move_files(
    &self,
    root: &str,
    paths: Vec<String>,
    to: &FolderBelow,
    attempt: &str,
  ) -> Result<Json, ApiError> {
    let what = format!("move {root:?} {paths:?} {to:?} {attempt:?}");
    let (root, to, folder) = (path(root)?, path(&to.root)?, to.folder.clone());
    self.change_files(&what, paths, move |paths| Request::MoveFiles {
      root: root.clone(),
      paths,
      to: to.clone(),
      folder: folder.clone(),
    })
  }

  pub(crate) fn delete_files(
    &self,
    root: &str,
    paths: Vec<String>,
    attempt: &str,
  ) -> Result<Json, ApiError> {
    let what = format!("delete {root:?} {paths:?} {attempt:?}");
    let root = path(root)?;
    self.change_files(&what, paths, move |paths| Request::DeleteFiles {
      root: root.clone(),
      paths,
    })
  }

  fn change_file(&self, request: &Request) -> Result<Json, ApiError> {
    match self.ask(request)? {
      Reply::Changed(_) => Ok(json!({})),
      _ => Err(unexpected()),
    }
  }

  /// Has the node change the files and folders `paths` in a job, with the
  /// request that `request` makes for some of them.
  fn change_files(
    &self,
    what: &str,
    paths: Vec<String>,
    request: impl Fn(Vec<String>) -> Request + Send + 'static,
  ) -> Result<Json, ApiError> {
    self.work(what, paths.len(), move |api| {
      let named: HashSet<&str> = paths.iter().map(String::as_str).collect();
      // A sidecar goes along with its file.
      let goes_along = |path: &str| {
        let file = path.strip_suffix(SIDECAR_SUFFIX);
        file.is_some_and(|file| named.contains(file))
      };
      let own: Vec<String> = paths
        .iter()
        .filter(|path| !goes_along(path))
        .cloned()
        .collect();
      let mut errors = Vec::with_capacity(own.len());
      for some in own.chunks(AT_ONCE) {
        match api.ask(&request(some.to_vec())) {
          Ok(Reply::Changed(changed)) => errors.extend(changed.into_iter().map(Result::err)),
          // Those before it were changed all the same.
          Ok(_) => errors.extend(vec![Some(unexpected().to_string()); some.len()]),
          Err(e) => errors.extend(vec![Some(e.to_string()); some.len()]),
        }
      }
      let mut errors = errors.into_iter();
      let answers = paths.iter().map(|path| {
        let error = if goes_along(path) {
          None
        } else {
          errors.next().flatten()
        };
        error.map_or_else(|| json!({}), |error| json!({ "error": error }))
      });
      Ok(answers.collect())
    })
  }
}
