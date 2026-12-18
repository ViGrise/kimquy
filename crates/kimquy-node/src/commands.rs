//! The requests commands send to a node, applied in one place whether they
//! arrive over the control channel or a command opens the store itself.

use std::path::Path;
use std::sync::Arc;

use kimquy_store::Store;

use crate::{Catalogs, Importer, NodeConfig, NodeError, PublishFolders, Publisher, Reply, Request};

/// Applies [`Request`]s: publishing through a [`Publisher`], importing
/// through an [`Importer`], reporting on [`PublishFolders`].
#[derive(Clone)]
pub struct Commands {
  publisher: Publisher,
  importer: Importer,
  folders: PublishFolders,
}

impl Commands {
  /// Commands for `publisher`, `importer` and `folders`.
  pub fn new(publisher: Publisher, importer: Importer, folders: PublishFolders) -> Self {
    Self {
      publisher,
      importer,
      folders,
    }
  }

  /// Opens the store and catalogs of `folder`, with the node's `config`.
  /// Only one process may hold a store, so this fails while a node runs on it.
  pub fn open(folder: &Path, config: NodeConfig) -> Result<Self, NodeError> {
    let catalogs = Catalogs::open(folder)?;
    let store = Arc::new(Store::open(folder).map_err(|e| {
      NodeError::Unavailable(format!(
        "cannot open the store in {} ({e})",
        folder.display()
      ))
    })?);
    let publisher = Publisher::new(folder, Arc::clone(&store), catalogs.clone());
    let folders = PublishFolders::new(
      config.folders().to_vec(),
      folder,
      Arc::clone(&store),
      publisher.clone(),
    );
    Ok(Self::new(
      publisher,
      Importer::new(folder, store, catalogs, config),
      folders,
    ))
  }

  /// Applies `request`.
  pub fn apply(&self, request: Request) -> Result<Reply, NodeError> {
    let publisher = &self.publisher;
    match request {
      Request::CreateCatalog {
        name,
        contact,
        defaults,
        recovery_out,
      } => publisher
        .create_catalog(&name, &contact, defaults, &recovery_out)
        .map(Reply::Catalog),
      Request::Publish {
        catalog,
        file,
        info,
      } => publisher
        .publish_file(catalog, &file, info)
        .map(Reply::Content),
      Request::Unpublish {
        catalog,
        content,
        reason,
        note,
      } => publisher
        .unpublish_file(catalog, content, reason, note)
        .map(|()| Reply::Removed),
      Request::Import { folder } => self.importer.import(&folder).map(Reply::Imported),
      Request::FolderStatus => self.folders.scan(false).map(Reply::Folders),
      Request::Read { .. } => Err(NodeError::Unavailable(
        "reading a file needs the network, which only a running node has".into(),
      )),
      Request::Needs => Err(NodeError::Unavailable(
        "finding catalogs that need holders needs the network, which only a running node has"
          .into(),
      )),
      Request::Status { .. } => Err(NodeError::Unavailable(
        "a catalog's status needs the network, which only a running node has".into(),
      )),
    }
  }
}
