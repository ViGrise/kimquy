//! The search index of the catalogs the node follows or publishes, and of
//! the text of files it keeps whole (`search.index_content`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use kimquy_catalog::{CatalogId, CatalogKind, DirectoryEntry, MergedView, Record};
use kimquy_content::ContentId;
use kimquy_store::Store;

use super::{Node, lock};
use crate::{Blocklist, NodeError};

/// How long one upkeep round may read the contents of files for the index,
/// so a large collection leaves time for syncing, audits and healing. The
/// next rounds read the rest.
const CONTENTS_TIME: Duration = Duration::from_secs(300);

/// What an index entry set was built from: the catalog's head, and the
/// ContentIDs whose text it holds.
pub(super) type Indexed = (Vec<u8>, Vec<ContentId>);

impl Node {
  /// Updates the search entries of each subscribed or published catalog
  /// whose head changed, or whose files kept whole changed where their text
  /// is indexed, and drops the entries of every other catalog.
  pub(super) async fn index(&self) -> Result<Vec<CatalogId>, NodeError> {
    let mut wanted = self.config().subscriptions();
    wanted.extend(self.published()?);
    let mut heads = Vec::new();
    for catalog in &wanted {
      if let Some(head) = self.catalogs.head(catalog)? {
        let contents = self.config().enabled("search.index_content", *catalog)?;
        let earlier = lock(&self.indexed).get(catalog).cloned();
        let bytes = head.encode()?;
        if contents || earlier.as_ref().is_none_or(|(head, _)| *head != bytes) {
          heads.push((*catalog, bytes, contents, earlier));
        }
      }
    }
    let dropped: Vec<CatalogId> = self
      .catalogs
      .known()?
      .into_iter()
      .filter(|c| !wanted.contains(c))
      .collect();
    let (catalogs, search) = (self.catalogs.clone(), Arc::clone(&self.search));
    let (store, blocklist) = (Arc::clone(&self.store), Arc::clone(&self.blocklist));
    let done = tokio::task::spawn_blocking(move || {
      let mut index = lock(&search);
      let search_error = |e: kimquy_search::SearchError| NodeError::Unavailable(e.to_string());
      for catalog in dropped {
        index.remove_catalog(catalog).map_err(search_error)?;
      }
      let until = Instant::now() + CONTENTS_TIME;
      let mut done: Vec<(CatalogId, Indexed)> = Vec::new();
      for (catalog, bytes, contents, earlier) in heads {
        let kind = match catalogs.head(&catalog)? {
          Some(head) => head.verify()?.0.header.kind,
          None => continue,
        };
        let mut texts = Vec::new();
        // A catalog whose trees are not all here yet is indexed after a later sync.
        match kind {
          CatalogKind::Content => {
            let Ok(Some((_, view))) = catalogs.view::<Record>(&catalog) else {
              continue;
            };
            let whole = if contents {
              whole_files(&store, &blocklist, &view)?
            } else {
              HashMap::new()
            };
            texts.extend(whole.keys().copied());
            texts.sort_unstable_by_key(|content| content.0);
            if earlier.is_some_and(|(head, held)| head == bytes && held == texts) {
              continue;
            }
            let complete = index
              .update_catalog(
                catalog,
                &view,
                &|content| whole.get(&content).cloned(),
                until,
              )
              .map_err(search_error)?;
            if !complete {
              continue;
            }
          }
          CatalogKind::Directory => {
            let Ok(Some((_, view))) = catalogs.view::<DirectoryEntry>(&catalog) else {
              continue;
            };
            if earlier.is_some_and(|(head, _)| head == bytes) {
              continue;
            }
            index
              .update_directory(catalog, &view)
              .map_err(search_error)?;
          }
          CatalogKind::Blocklist => {}
        }
        done.push((catalog, (bytes, texts)));
      }
      Ok::<_, NodeError>(done)
    })
    .await
    .map_err(|e| NodeError::Unavailable(e.to_string()))??;
    let mut indexed = lock(&self.indexed);
    let mut rebuilt = Vec::new();
    for (catalog, from) in done {
      indexed.insert(catalog, from);
      rebuilt.push(catalog);
    }
    Ok(rebuilt)
  }
}

/// The files of `view` the store keeps whole, with their paths.
fn whole_files(
  store: &Store,
  blocklist: &Blocklist,
  view: &MergedView<Record>,
) -> Result<HashMap<ContentId, PathBuf>, NodeError> {
  let mut whole = HashMap::new();
  for (_, visible) in view.iter() {
    let content = visible.entry.content_id;
    if blocklist.contains(&content) {
      continue;
    }
    if let Some(path) = store
      .whole_file_path(content)
      .map_err(|e| NodeError::Unavailable(e.to_string()))?
    {
      whole.insert(content, path);
    }
  }
  Ok(whole)
}
