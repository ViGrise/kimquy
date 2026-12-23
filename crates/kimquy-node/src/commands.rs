//! The requests commands send to a node, applied in one place whether they
//! arrive over the control channel or a command opens the store itself.

use std::path::Path;
use std::sync::Arc;

use kimquy_store::{Store, StoreError};

use crate::updates::Updates;

use crate::{
  Arrived, Blocklist, Catalogs, FileRoots, Importer, NodeConfig, NodeError, PublishFolders,
  Publisher, Reply, Request, ownership,
};

/// Applies [`Request`]s: publishing through a [`Publisher`], importing
/// through an [`Importer`], reporting on [`PublishFolders`].
#[derive(Clone)]
pub struct Commands {
  publisher: Publisher,
  importer: Importer,
  folders: PublishFolders,
  catalogs: Catalogs,
  store: Arc<Store>,
  updates: Updates,
  config: NodeConfig,
}

impl Commands {
  /// Commands for `publisher`, `importer` and `folders`, over the node's
  /// `catalogs` and `store`, with its `config`.
  pub fn new(
    publisher: Publisher,
    importer: Importer,
    folders: PublishFolders,
    catalogs: Catalogs,
    store: Arc<Store>,
    config: NodeConfig,
  ) -> Self {
    Self {
      updates: Updates::new(publisher.folder(), catalogs.clone()),
      config,
      publisher,
      importer,
      folders,
      catalogs,
      store,
    }
  }

  /// Opens the store and catalogs of `folder`, with the node's `config`.
  /// Only one process may hold a store, so this fails while a node runs on it.
  pub fn open(folder: &Path, config: NodeConfig) -> Result<Self, NodeError> {
    let catalogs = Catalogs::open(folder)?;
    let store = Arc::new(Store::open(folder).map_err(|e| match e {
      StoreError::InUse => NodeError::StoreInUse,
      e => NodeError::Unavailable(format!(
        "cannot open the store in {} ({e})",
        folder.display()
      )),
    })?);
    let blocklist = Arc::new(Blocklist::load(&config, &catalogs)?);
    let publisher = Publisher::new(folder, Arc::clone(&store), catalogs.clone(), blocklist);
    publisher.set_threads(config.compute_threads()?);
    let folders = PublishFolders::new(
      config.folders().to_vec(),
      folder,
      Arc::clone(&store),
      publisher.clone(),
    );
    Ok(Self::new(
      publisher,
      Importer::new(folder, Arc::clone(&store), catalogs.clone(), config.clone()),
      folders,
      catalogs,
      store,
      config,
    ))
  }

  /// The folders whose files may be shown and changed.
  fn roots(&self) -> Result<FileRoots, NodeError> {
    FileRoots::of(&self.config, self.publisher.folder())
  }

  /// Applies `request`, and logs it when it signs a change, makes a key or
  /// changes files.
  pub fn apply(&self, request: Request) -> Result<Reply, NodeError> {
    let signs = request.signs();
    let reply = self.answer(request);
    if let Some((action, catalog)) = signs {
      let created = match &reply {
        Ok(Reply::Catalog(created)) => Some(*created),
        _ => None,
      };
      let catalog = catalog.or(created).map(tracing::field::display);
      match &reply {
        Ok(_) => tracing::info!(action, catalog, "Done"),
        Err(error) => tracing::warn!(action, catalog, %error, "Failed"),
      }
    }
    reply
  }

  fn answer(&self, request: Request) -> Result<Reply, NodeError> {
    let publisher = &self.publisher;
    match request {
      Request::CreateCatalog {
        kind,
        name,
        contact,
        defaults,
        recovery,
      } => publisher
        .create(kind, &name, &contact, defaults, recovery)
        .map(Reply::Catalog),
      Request::EditCatalog { catalog, edit } => publisher
        .edit_catalog(catalog, edit)
        .map(|()| Reply::Catalog(catalog)),
      Request::SignerKey { catalog } => publisher.signer_key(catalog).map(Reply::Key),
      Request::AddSigner {
        catalog,
        key,
        label,
      } => publisher
        .add_signer(catalog, key, label)
        .map(|()| Reply::Catalog(catalog)),
      Request::RevokeSigner {
        catalog,
        key,
        discard,
      } => publisher
        .revoke_signer(catalog, key, discard)
        .map(|()| Reply::Catalog(catalog)),
      Request::ListCatalog {
        directory,
        catalog,
        info,
      } => publisher
        .list_catalog(directory, catalog, info)
        .map(|()| Reply::Catalog(directory)),
      Request::UnlistCatalog { directory, catalog } => publisher
        .unlist_catalog(directory, catalog)
        .map(|()| Reply::Catalog(directory)),
      Request::Block {
        blocklist,
        content,
        reason,
        note,
      } => publisher
        .block(blocklist, content, reason, note)
        .map(|()| Reply::Catalog(blocklist)),
      Request::Unblock { blocklist, content } => publisher
        .unblock(blocklist, content)
        .map(|()| Reply::Catalog(blocklist)),
      Request::Review { catalog } => self
        .updates
        .waiting(&self.config, catalog)
        .map(Reply::Waiting),
      Request::Approve {
        catalog,
        version,
        files,
      } => self
        .updates
        .approve(&self.config, catalog, version, &files)
        .map(Reply::Approved),
      Request::RequestOwner {
        catalog,
        out,
        next_recovery,
      } => {
        let (key, request) = publisher.owner_request(catalog, next_recovery)?;
        if let Some(out) = out {
          ownership::write_request(&out, &request)?;
        }
        Ok(Reply::Requested(key, request))
      }
      Request::TransferOwner {
        catalog,
        request,
        key,
        recovery,
      } => publisher
        .transfer_owner(catalog, request, key, recovery)
        .map(|()| Reply::Catalog(catalog)),
      Request::RecoverCatalog {
        catalog,
        recovery,
        next_recovery,
      } => publisher
        .recover_catalog(catalog, recovery, next_recovery)
        .map(|()| Reply::Catalog(catalog)),
      Request::Publish {
        catalog,
        file,
        info,
      } => publisher
        .publish_file(catalog, &file, info)
        .map(Reply::Content),
      Request::PublishArrived {
        catalog,
        files,
        replace,
      } => publisher
        .publish_arrived(catalog, files, replace)
        .map(arrived),
      Request::TakeIn {
        folder,
        files,
        settings,
      } => self
        .folders
        .take_in(&folder, &files, settings.as_ref())
        .map(arrived),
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
      Request::FolderInside { folder, name } => {
        self.folders.inside(&folder, &name).map(Reply::FolderInside)
      }
      Request::Declare {
        folder,
        names,
        settings,
        replace,
      } => self
        .folders
        .declare(&folder, &names, settings.as_ref(), replace)
        .map(Reply::Declared),
      Request::ListFiles { root, path, skip } => self
        .folders
        .list(&self.roots()?, &root, &path, skip)
        .map(Reply::FilesPage),
      Request::MeasureFiles { root, paths } => self
        .folders
        .measure(&self.roots()?, &root, &paths)
        .map(Reply::Measured),
      Request::MakeFolder { root, path } => self
        .folders
        .make_folder(&self.roots()?, &root, &path)
        .map(|()| Reply::Changed(vec![Ok(())])),
      Request::RenameFile { root, path, name } => self
        .folders
        .rename(&self.roots()?, &root, &path, &name)
        .map(|()| Reply::Changed(vec![Ok(())])),
      Request::MoveFiles {
        root,
        paths,
        to,
        folder,
      } => self
        .folders
        .move_files(&self.roots()?, &root, &paths, (&to, &folder))
        .map(changed),
      Request::DeleteFiles { root, paths } => Ok(changed(self.folders.delete_files(
        &self.roots()?,
        &root,
        &paths,
      ))),
      Request::PutFiles { root, files } => Ok(arrived(self.folders.put_files(
        &self.roots()?,
        &root,
        &files,
      ))),
      Request::StoreList { catalog, after } => {
        crate::listing::list(&self.catalogs, &self.store, catalog, after).map(Reply::Listing)
      }
      Request::CatalogFolder {
        catalog,
        path,
        skip,
      } => crate::listing::folder(&self.catalogs, &self.store, catalog, &path, skip)
        .map(Reply::CatalogFolder),
      Request::Reindex => self
        .store
        .reindex()
        .map(Reply::Reindexed)
        .map_err(|e| NodeError::Unavailable(e.to_string())),
      Request::Read { .. } => Err(NodeError::Unavailable(
        "reading a file needs the network, which only a running node has".into(),
      )),
      Request::Mount { .. } | Request::Unmount { .. } => Err(NodeError::Unavailable(
        "a mount is served by a running node; start it with kimquy run".into(),
      )),
      Request::Needs => Err(NodeError::Unavailable(
        "finding catalogs that need holders needs the network, which only a running node has"
          .into(),
      )),
      Request::Reload { .. } | Request::Restart => Err(NodeError::Unavailable(
        "no node runs on this store; it reads the configuration file as it starts".into(),
      )),
      Request::FileTransfers { .. }
      | Request::FileTransfer { .. }
      | Request::NetworkMap
      | Request::Seeds
      | Request::Names
      | Request::Overview => Err(NodeError::Unavailable(
        "no node runs on this store; start it with kimquy run".into(),
      )),
      Request::Status { .. } => Err(NodeError::Unavailable(
        "a catalog's status needs the network, which only a running node has".into(),
      )),
    }
  }
}

/// The answer about files to change, of which each has its own.
fn changed(files: Vec<Result<(), NodeError>>) -> Reply {
  let files = files.into_iter();
  Reply::Changed(files.map(|one| one.map_err(|e| e.to_string())).collect())
}

/// The answer about files that arrived, of which each has its own.
fn arrived(files: Vec<Result<Arrived, NodeError>>) -> Reply {
  let files = files.into_iter();
  Reply::Arrived(files.map(|one| one.map_err(|e| e.to_string())).collect())
}
