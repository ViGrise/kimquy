//! Publishes files that arrived from another computer. A path in the catalog
//! names one file, and a file that is listed stays where it is.

use std::collections::HashMap;
use std::path::PathBuf;

use kimquy_catalog::{CatalogId, Record};
use kimquy_content::ContentId;

use crate::{FileInfo, NewFile, NodeError, Placing, Publisher, parallel};

/// What became of a file that arrived.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arrived {
  /// The catalog lists it.
  Published(ContentId),
  /// It is in the publish folder, whose next scan publishes it.
  Placed,
  /// The same content is at this path already, and stays there.
  There(String),
}

impl Publisher {
  /// Publishes `files` in one version of `catalog`, and removes each that is
  /// dealt with. A file at a path that another one has is refused unless
  /// `replace` is set; it is then the next version of that file, whose
  /// earlier one a tombstone removes.
  pub fn publish_arrived(
    &self,
    catalog: CatalogId,
    files: Vec<(PathBuf, FileInfo)>,
    replace: bool,
  ) -> Result<Vec<Result<Arrived, NodeError>>, NodeError> {
    // What the catalog lists, by content and by path.
    let mut paths: HashMap<ContentId, String> = HashMap::new();
    let mut contents: HashMap<String, ContentId> = HashMap::new();
    if let Some((_, view)) = self.catalogs().view::<Record>(&catalog)? {
      for (_, visible) in view.iter() {
        let record = &visible.entry;
        paths.insert(record.content_id, record.path.clone());
        contents.insert(record.path.clone(), record.content_id);
      }
    }
    let hashed = parallel::map(self.threads(), &files, |(file, _)| {
      self.check_running()?;
      Ok::<_, NodeError>(ContentId::of_file(file)?)
    });
    let mut arrived = Vec::with_capacity(files.len());
    // The files to publish, and where their answers go.
    let (mut new, mut places) = (Vec::new(), Vec::new());
    for ((file, info), content) in files.iter().zip(hashed) {
      let content = match content {
        Ok(content) => content,
        Err(e) => {
          arrived.push(Err(e));
          continue;
        }
      };
      if let Some(path) = paths.get(&content)
        && !(replace && *path == info.path)
      {
        arrived.push(Ok(Arrived::There(path.clone())));
        continue;
      }
      let replaces = contents
        .get(&info.path)
        .copied()
        .filter(|there| *there != content);
      if replaces.is_some() && !replace {
        arrived.push(Err(NodeError::Refused(format!(
          "another file is at {} in the catalog",
          info.path
        ))));
        continue;
      }
      paths.insert(content, info.path.clone());
      contents.insert(info.path.clone(), content);
      places.push(arrived.len());
      arrived.push(Ok(Arrived::Published(content)));
      new.push(NewFile {
        file: file.clone(),
        content: Some(content),
        info: info.clone(),
        placing: Placing {
          adopt: true,
          replaces,
          unpublish_replaced: replaces.is_some(),
          ..Placing::default()
        },
      });
    }
    if !new.is_empty() {
      for (at, published) in places.into_iter().zip(self.publish_all(catalog, new)?) {
        arrived[at] = published.map(Arrived::Published);
      }
    }
    for ((file, _), arrived) in files.iter().zip(&arrived) {
      if arrived.is_ok() {
        // One that stays is removed with the other old arrivals.
        let _ = std::fs::remove_file(file);
      }
    }
    Ok(arrived)
  }
}
