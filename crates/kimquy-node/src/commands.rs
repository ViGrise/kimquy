//! The requests commands send to a node, applied in one place whether they
//! arrive over the control channel or a command opens the store itself.

use std::path::Path;
use std::sync::Arc;

use kimquy_store::{Store, StoreError};

use crate::updates::Updates;

use crate::{
  Blocklist, Catalogs, Importer, NewFile, NodeConfig, NodeError, Placing, PublishFolders,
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

  /// Applies `request`, and logs it when it signs a change or makes a key.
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
      Request::PublishArrived { catalog, files } => {
        let arrived = files.iter().map(|(file, info)| NewFile {
          file: file.clone(),
          content: None,
          info: info.clone(),
          placing: Placing {
            adopt: true,
            ..Placing::default()
          },
        });
        let published = publisher.publish_all(catalog, arrived.collect())?;
        for ((file, _), published) in files.iter().zip(&published) {
          if published.is_ok() {
            // One that stays is removed with the other old arrivals.
            let _ = std::fs::remove_file(file);
          }
        }
        let published = published.into_iter();
        Ok(Reply::Arrived(
          published
            .map(|one| one.map(Some).map_err(|e| e.to_string()))
            .collect(),
        ))
      }
      Request::TakeIn {
        folder,
        files,
        settings,
      } => {
        let taken = self.folders.take_in(&folder, &files, settings.as_ref())?;
        let taken = taken.into_iter();
        Ok(Reply::Arrived(
          taken
            .map(|one| one.map(|()| None).map_err(|e| e.to_string()))
            .collect(),
        ))
      }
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
