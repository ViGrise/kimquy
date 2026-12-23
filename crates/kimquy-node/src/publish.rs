//! The publish API: creating catalogs and putting files in them, signed and
//! licensed. Content enters the network only this way or through a publish
//! folder (runtime invariant 7).

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use kimquy_bittorrent::{Torrent, torrent_of_file};
use kimquy_catalog::tree::{self, FolderNodes, Key};
use kimquy_catalog::{
  BlockChoice, Branch, BranchEdit, BranchRoot, CatalogHead, CatalogId, CatalogKind,
  CompressionCodec, Entry, KeyId, License, PublicKey, PublisherParams, Record, RemovalReason,
  SourceRef, Tombstone,
};
use kimquy_content::{
  BlockSize, CodecChoice, CompressionOptions, ContentId, replace_file, temporary_in,
};
use kimquy_erasure::{CodingParams, EncodeOptions, ShardId, ShardSink, encode_file};
use kimquy_store::{Owner, Store};

use crate::{
  Blocklist, CatalogEdit, Catalogs, Given, ListingInfo, NewRecovery, NodeError, editing, lock,
  ownership, parallel,
};

/// How a published file is encoded and kept, and which earlier version it
/// replaces.
#[derive(Debug, Clone, Default)]
pub struct Placing {
  /// Coding and compression parameters that lie over the catalog's.
  pub encoding: PublisherParams,
  /// Serve the file from where it is, such as a publish folder, instead of
  /// keeping a copy in the store.
  pub link: bool,
  /// Take the file into the store instead of copying it, where the drive
  /// allows it; the publisher removes it once it is published.
  pub adopt: bool,
  /// The earlier version of the file, which the record names.
  pub replaces: Option<ContentId>,
  /// Whether a tombstone also removes the earlier version from the catalog.
  pub unpublish_replaced: bool,
}

/// What a published file is called and how it may be used.
#[derive(Debug, Clone)]
pub struct FileInfo {
  /// Path and file name in the catalog.
  pub path: String,
  /// Title, for search.
  pub title: String,
  /// MIME type; guessed from the file name when `None`.
  pub media_type: Option<String>,
  /// License. Required.
  pub license: License,
  /// Credit text the license requires.
  pub attribution: Option<String>,
  /// External sources of the same file, such as an archive's URL.
  pub sources: Vec<SourceRef>,
}

/// A file to publish.
#[derive(Debug, Clone)]
pub struct NewFile {
  /// Where it is.
  pub file: PathBuf,
  /// Its ContentID, when the caller hashed it already. A file that differs
  /// from it is not published.
  pub content: Option<ContentId>,
  /// Its name, title and license.
  pub info: FileInfo,
  /// How it is encoded and kept.
  pub placing: Placing,
}

/// A change a command asks of a node: to the catalogs it publishes, or to
/// what its store holds.
#[derive(Debug, Clone)]
pub enum Request {
  /// Creates a catalog; see [`Publisher::create_catalog`].
  CreateCatalog {
    /// What it lists.
    kind: CatalogKind,
    /// Name shown to people who browse or subscribe.
    name: String,
    /// Address for copyright complaints.
    contact: String,
    /// Publisher parameters signed into the header.
    defaults: PublisherParams,
    /// The recovery key it gets.
    recovery: NewRecovery,
  },
  /// Changes a catalog's header; see [`Publisher::edit_catalog`].
  EditCatalog {
    /// The catalog.
    catalog: CatalogId,
    /// What to change.
    edit: CatalogEdit,
  },
  /// Asks for this node's key in a catalog; see [`Publisher::signer_key`].
  SignerKey {
    /// The catalog.
    catalog: CatalogId,
  },
  /// Lets another node publish in a catalog; see [`Publisher::add_signer`].
  AddSigner {
    /// The catalog.
    catalog: CatalogId,
    /// The other node's key.
    key: KeyId,
    /// Whose it is.
    label: String,
  },
  /// Stops a signer; see [`Publisher::revoke_signer`].
  RevokeSigner {
    /// The catalog.
    catalog: CatalogId,
    /// The signer.
    key: KeyId,
    /// Whether what it published goes, too.
    discard: bool,
  },
  /// Lists a catalog in a directory; see [`Publisher::list_catalog`].
  ListCatalog {
    /// The directory.
    directory: CatalogId,
    /// The catalog.
    catalog: CatalogId,
    /// What the directory says about it.
    info: ListingInfo,
  },
  /// Takes a catalog off a directory; see [`Publisher::unlist_catalog`].
  UnlistCatalog {
    /// The directory.
    directory: CatalogId,
    /// The catalog.
    catalog: CatalogId,
  },
  /// Blocks a file in a blocklist; see [`Publisher::block`].
  Block {
    /// The blocklist.
    blocklist: CatalogId,
    /// The file.
    content: ContentId,
    /// Why.
    reason: RemovalReason,
    /// Free text about the block.
    note: Option<String>,
  },
  /// Lifts a block; see [`Publisher::unblock`].
  Unblock {
    /// The blocklist.
    blocklist: CatalogId,
    /// The file.
    content: ContentId,
  },
  /// Lists the files of a locked catalog that wait for approval.
  Review {
    /// The catalog.
    catalog: CatalogId,
  },
  /// Approves files of a locked catalog that wait, for this node to hold and
  /// read.
  Approve {
    /// The catalog.
    catalog: CatalogId,
    /// The version that was looked at, as [`crate::Waiting::version`] names
    /// it; the node refuses when the catalog changed since.
    version: Option<[u8; 32]>,
    /// The files; all that wait when empty.
    files: Vec<ContentId>,
  },
  /// Asks to own a catalog; see [`Publisher::request_owner`].
  RequestOwner {
    /// The catalog.
    catalog: CatalogId,
    /// New file for the request, which the reply carries anyway.
    out: Option<PathBuf>,
    /// The recovery key that counts after the handover.
    next_recovery: NewRecovery,
  },
  /// Hands a catalog to another node; see [`Publisher::transfer_owner`].
  TransferOwner {
    /// The catalog.
    catalog: CatalogId,
    /// The other node's request.
    request: Given,
    /// The key that asks.
    key: KeyId,
    /// The recovery key of the catalog.
    recovery: Given,
  },
  /// Gives a catalog a new owner key; see [`Publisher::recover_catalog`].
  RecoverCatalog {
    /// The catalog.
    catalog: CatalogId,
    /// Its recovery key.
    recovery: Given,
    /// The next recovery key.
    next_recovery: NewRecovery,
  },
  /// Publishes a file; see [`Publisher::publish_file`].
  Publish {
    /// The catalog.
    catalog: CatalogId,
    /// The file.
    file: PathBuf,
    /// Its name, title and license.
    info: FileInfo,
  },
  /// Publishes files that arrived for this; see
  /// [`Publisher::publish_arrived`].
  PublishArrived {
    /// The catalog.
    catalog: CatalogId,
    /// Each file with what it is called and how it may be used.
    files: Vec<(PathBuf, FileInfo)>,
    /// Whether they take the place of other files at their paths.
    replace: bool,
  },
  /// Puts files that arrived into a publish folder; see
  /// [`crate::PublishFolders::take_in`].
  TakeIn {
    /// The publish folder.
    folder: PathBuf,
    /// Each file with its path in the folder, with `/` between names.
    files: Vec<(PathBuf, String)>,
    /// What they are published under; `None` leaves it to the folder.
    settings: Option<crate::FileSettings>,
  },
  /// Removes a file; see [`Publisher::unpublish_file`].
  Unpublish {
    /// The catalog.
    catalog: CatalogId,
    /// The file.
    content: ContentId,
    /// Why it is removed.
    reason: RemovalReason,
    /// Free text about the removal.
    note: Option<String>,
  },
  /// Writes a file read from the network to `out`; see [`crate::Node::read`].
  /// Only a running node answers it.
  Read {
    /// The file.
    content: ContentId,
    /// A path that does not exist yet.
    out: PathBuf,
  },
  /// Mounts the node's catalogs on an empty folder, read-only. Only a
  /// running node answers it.
  Mount {
    /// The folder.
    folder: PathBuf,
  },
  /// Unmounts a folder. Only a running node answers it.
  Unmount {
    /// The folder.
    folder: PathBuf,
  },
  /// Reports what the node does at a glance; see [`crate::Node::overview`].
  /// Only a running node answers it.
  Overview,
  /// The files on their way to and from the node, or only those of one peer.
  FileTransfers {
    /// The peer.
    with: Option<crate::PeerId>,
  },
  /// The contacts of the node and the peers it transfers files with.
  NetworkMap,
  /// The seeds the node joins through, and which answer.
  Seeds,
  /// What the nodes this node knows call themselves.
  Names,
  /// One of them, with its peers.
  FileTransfer {
    /// The file.
    content: ContentId,
    /// Why it moves.
    flow: crate::Flow,
  },
  /// Reports a catalog's holders and durability; see [`crate::Node::status`].
  /// Only a running node answers it.
  Status {
    /// The catalog.
    catalog: CatalogId,
  },
  /// Lists catalogs with fewer holders than shards per group; see
  /// [`crate::Node::needs`]. Only a running node answers it.
  Needs,
  /// Reports what each publish folder holds and what its next scan does;
  /// see [`crate::PublishFolders::scan`].
  FolderStatus,
  /// Lists what a folder of a publish folder holds, with the license of each
  /// file; see [`crate::PublishFolders::inside`].
  FolderInside {
    /// The publish folder.
    folder: PathBuf,
    /// The path inside it, with `/` between names; empty for all of it.
    name: String,
  },
  /// Declares the license of files and folders of a publish folder; see
  /// [`crate::PublishFolders::declare`].
  Declare {
    /// The publish folder.
    folder: PathBuf,
    /// Paths inside it, with `/` between names.
    names: Vec<String>,
    /// The declaration; `None` drops the earlier one.
    settings: Option<crate::FileSettings>,
    /// Whether files and folders below the named folders lose theirs.
    replace: bool,
  },
  /// Lists what a folder below a root holds; see
  /// [`crate::PublishFolders::list`].
  ListFiles {
    /// The root; see [`crate::FileRoots`].
    root: PathBuf,
    /// The path below it, with `/` between names; empty for the root.
    path: String,
    /// Folders and files to pass over, as many as earlier pages gave.
    skip: u64,
  },
  /// Tells how much is in files and folders; see
  /// [`crate::PublishFolders::measure`].
  MeasureFiles {
    /// The root.
    root: PathBuf,
    /// Paths below it.
    paths: Vec<String>,
  },
  /// Makes a folder; see [`crate::PublishFolders::make_folder`].
  MakeFolder {
    /// The root.
    root: PathBuf,
    /// The path below it.
    path: String,
  },
  /// Gives a file or folder another name; see
  /// [`crate::PublishFolders::rename`].
  RenameFile {
    /// The root.
    root: PathBuf,
    /// The path below it.
    path: String,
    /// The new name.
    name: String,
  },
  /// Moves files and folders; see [`crate::PublishFolders::move_files`].
  MoveFiles {
    /// The root.
    root: PathBuf,
    /// Paths below it.
    paths: Vec<String>,
    /// The root they go to.
    to: PathBuf,
    /// The folder below it.
    folder: String,
  },
  /// Deletes files and folders; see [`crate::PublishFolders::delete_files`].
  DeleteFiles {
    /// The root.
    root: PathBuf,
    /// Paths below it.
    paths: Vec<String>,
  },
  /// Puts files that arrived below a root; see
  /// [`crate::PublishFolders::put_files`].
  PutFiles {
    /// The root.
    root: PathBuf,
    /// Each file with its path below the root, with `/` between names.
    files: Vec<(PathBuf, String)>,
  },
  /// Lists what the store keeps of the files content catalogs list, one
  /// page at a time; see [`crate::Listing`].
  StoreList {
    /// Only this catalog.
    catalog: Option<CatalogId>,
    /// The last file of the page before, to list the files after it.
    after: Option<(CatalogId, ContentId)>,
  },
  /// Lists what one folder of a content catalog holds, one page at a time;
  /// see [`crate::CatalogFolder`].
  CatalogFolder {
    /// The catalog.
    catalog: CatalogId,
    /// The folder's path; empty for the top folder.
    path: String,
    /// Folders and files to pass over, as many as earlier pages gave.
    skip: u64,
  },
  /// Rebuilds the store's index from the store folder.
  Reindex,
  /// Takes files from a folder; see [`crate::Importer::import`].
  Import {
    /// The folder.
    folder: PathBuf,
  },
  /// Reads the configuration file again and runs with it; see
  /// [`crate::Node::reload`]. Only a running node answers it.
  Reload {
    /// The configuration file.
    config: PathBuf,
  },
  /// Has the program that runs the node stop and start it again, with the
  /// configuration file as it is then; see [`crate::Node::restart_requests`].
  /// Only a running node answers it.
  Restart,
}

impl Request {
  /// Whether the request may change something that others should learn of, so
  /// a running node begins a round after it.
  pub(crate) fn changes(&self) -> bool {
    !matches!(
      self,
      Self::Review { .. }
        | Self::FolderStatus
        | Self::FolderInside { .. }
        | Self::ListFiles { .. }
        | Self::MeasureFiles { .. }
        | Self::StoreList { .. }
        | Self::CatalogFolder { .. }
    )
  }

  /// What the logs call the request, with its catalog, when it signs a change
  /// or makes a key, has the next scan sign one, or changes files.
  pub(crate) fn signs(&self) -> Option<(&'static str, Option<CatalogId>)> {
    Some(match self {
      Self::CreateCatalog { .. } => ("create a catalog", None),
      Self::EditCatalog { catalog, .. } => ("edit a catalog", Some(*catalog)),
      Self::SignerKey { catalog } => ("show the signer key", Some(*catalog)),
      Self::AddSigner { catalog, .. } => ("add a signer", Some(*catalog)),
      Self::RevokeSigner { catalog, .. } => ("revoke a signer", Some(*catalog)),
      Self::RequestOwner { catalog, .. } => ("ask to own a catalog", Some(*catalog)),
      Self::TransferOwner { catalog, .. } => ("hand a catalog over", Some(*catalog)),
      Self::RecoverCatalog { catalog, .. } => ("replace the owner key", Some(*catalog)),
      Self::ListCatalog { directory, .. } => ("list a catalog", Some(*directory)),
      Self::UnlistCatalog { directory, .. } => ("unlist a catalog", Some(*directory)),
      Self::Block { blocklist, .. } => ("block a file", Some(*blocklist)),
      Self::Unblock { blocklist, .. } => ("unblock a file", Some(*blocklist)),
      Self::Approve { catalog, .. } => ("approve files", Some(*catalog)),
      Self::Publish { catalog, .. } => ("publish a file", Some(*catalog)),
      Self::PublishArrived { catalog, .. } => ("publish files", Some(*catalog)),
      Self::TakeIn { .. } => ("take files into a publish folder", None),
      Self::Unpublish { catalog, .. } => ("remove a file", Some(*catalog)),
      Self::Declare { .. } => ("declare a license", None),
      Self::RenameFile { .. } => ("rename a file or folder", None),
      Self::MoveFiles { .. } => ("move files", None),
      Self::DeleteFiles { .. } => ("delete files", None),
      Self::PutFiles { .. } => ("take files into a folder", None),
      _ => return None,
    })
  }
}

/// What a [`Request`] made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
  /// The catalog that was created or changed.
  Catalog(CatalogId),
  /// The key with which this node publishes in a catalog.
  Key(KeyId),
  /// The key that asks to own a catalog, and the request for its owner.
  Requested(KeyId, Vec<u8>),
  /// The published file.
  Content(ContentId),
  /// What became of each file, or what kept it out.
  Arrived(Vec<Result<crate::Arrived, String>>),
  /// The file was removed.
  Removed,
  /// The folder was mounted or unmounted.
  Mounted,
  /// What an import took.
  Imported(crate::Imported),
  /// Where a read file's shards came from.
  Read(crate::ReadReport),
  /// The node at a glance.
  Overview(crate::Overview),
  /// The files on their way.
  FileTransfers(Vec<crate::FileTransfer>),
  /// One of them, with its peers, unless it ended.
  FileTransfer(Option<crate::TransferDetails>),
  /// Contacts and transfer peers with their countries.
  NetworkMap(crate::NetworkMap),
  /// The seeds, each asked whether it is there.
  Seeds(Vec<crate::SeedStatus>),
  /// The names of other nodes.
  Names(crate::NodeNames),
  /// A catalog's holders and durability.
  Status(crate::CatalogStatus),
  /// Catalogs that need holders.
  Needs(Vec<crate::Need>),
  /// The state of each publish folder.
  Folders(Vec<crate::FolderReport>),
  /// What a folder of a publish folder holds.
  FolderInside(crate::FolderInside),
  /// A page of what a folder below a root holds.
  FilesPage(crate::FilesPage),
  /// How much is in files and folders.
  Measured(crate::Measured),
  /// Whether each file or folder was changed, or what kept it as it is.
  Changed(Vec<Result<(), String>>),
  /// What a declaration changed.
  Declared(crate::Declared),
  /// The files of a catalog that wait for approval.
  Waiting(crate::Waiting),
  /// How many files were approved.
  Approved(u64),
  /// A page of the store's listing.
  Listing(crate::Listing),
  /// A page of what a folder of a catalog holds.
  CatalogFolder(crate::CatalogFolder),
  /// What a reindex found.
  Reindexed(kimquy_store::ReindexReport),
  /// The changed options that take effect after a restart.
  Reloaded(Vec<String>),
  /// The node is asked to restart.
  Restarting,
}

/// Applies changes to the catalogs published from one store folder. Files
/// are encoded side by side; branch versions are signed one at a time, each
/// from the one before.
#[derive(Clone)]
pub struct Publisher {
  folder: PathBuf,
  store: Arc<Store>,
  catalogs: Catalogs,
  blocklist: Arc<Blocklist>,
  changing: Arc<Mutex<()>>,
  arriving: Arc<Mutex<HashMap<ContentId, usize>>>,
  threads: Arc<AtomicUsize>,
  /// Set when the node stops, which ends the encoding of files.
  stopping: Arc<AtomicBool>,
}

/// Marks a file that enters the store before a catalog lists it, so that
/// [`Publisher::release_unlisted`] leaves it alone.
struct Arriving {
  content: ContentId,
  /// How many publications of each file are under way.
  all: Arc<Mutex<HashMap<ContentId, usize>>>,
}

impl Arriving {
  fn new(all: &Arc<Mutex<HashMap<ContentId, usize>>>, content: ContentId) -> Self {
    *lock(all).entry(content).or_default() += 1;
    Self {
      content,
      all: Arc::clone(all),
    }
  }
}

impl Drop for Arriving {
  fn drop(&mut self) {
    let mut all = lock(&self.all);
    if let Some(count) = all.get_mut(&self.content) {
      *count -= 1;
      if *count == 0 {
        all.remove(&self.content);
      }
    }
  }
}

/// A file in the store that its catalog does not list yet.
struct Prepared {
  record: Record,
  unpublish_replaced: bool,
  arriving: Arriving,
}

impl Publisher {
  /// A publisher for the store folder `folder`, its store and its catalogs,
  /// which refuses to publish what `blocklist` holds.
  pub fn new(
    folder: &Path,
    store: Arc<Store>,
    catalogs: Catalogs,
    blocklist: Arc<Blocklist>,
  ) -> Self {
    Self {
      folder: folder.to_path_buf(),
      store,
      catalogs,
      blocklist,
      changing: Arc::new(Mutex::new(())),
      arriving: Arc::default(),
      threads: Arc::new(AtomicUsize::new(parallel::default_threads())),
      stopping: Arc::default(),
    }
  }

  /// Encodes files on up to `threads` threads (`compute.threads`), here and
  /// in every clone.
  pub(crate) fn set_threads(&self, threads: usize) {
    self.threads.store(threads, Ordering::Relaxed);
  }

  /// Has files that are being published fail soon, here and in every clone,
  /// since the node stops. The next scan publishes those of a folder.
  pub(crate) fn stop(&self) {
    self.stopping.store(true, Ordering::Relaxed);
  }

  /// Fails once the node stops.
  pub(crate) fn check_running(&self) -> Result<(), NodeError> {
    if self.stopping.load(Ordering::Relaxed) {
      return Err(NodeError::Unavailable("the node is stopping".into()));
    }
    Ok(())
  }

  pub(crate) fn threads(&self) -> usize {
    self.threads.load(Ordering::Relaxed)
  }

  /// Creates a catalog whose owner key, used as its only signer, stays in
  /// the store folder, with `defaults` signed into its header and the recovery
  /// key `recovery`, which a path has written to a new file for the operator
  /// to move offline. Returns the CatalogID.
  pub fn create_catalog(
    &self,
    name: &str,
    contact: &str,
    defaults: PublisherParams,
    recovery: impl Into<NewRecovery>,
  ) -> Result<CatalogId, NodeError> {
    self.create(CatalogKind::Content, name, contact, defaults, recovery)
  }

  /// Creates a catalog of `kind`; see [`Publisher::create_catalog`].
  pub fn create(
    &self,
    kind: CatalogKind,
    name: &str,
    contact: &str,
    defaults: PublisherParams,
    recovery: impl Into<NewRecovery>,
  ) -> Result<CatalogId, NodeError> {
    let _changing = self.changing();
    ownership::create(
      &self.folder,
      &self.catalogs,
      kind,
      name,
      contact,
      defaults,
      &recovery.into(),
    )
  }

  /// Held while a change reads a catalog and signs its next version.
  pub(crate) fn changing(&self) -> MutexGuard<'_, ()> {
    lock(&self.changing)
  }

  pub(crate) fn folder(&self) -> &Path {
    &self.folder
  }

  pub(crate) fn catalogs(&self) -> &Catalogs {
    &self.catalogs
  }

  /// Changes what the header of `catalog`, which this node owns, says.
  pub fn edit_catalog(&self, catalog: CatalogId, edit: CatalogEdit) -> Result<(), NodeError> {
    let _changing = self.changing();
    editing::edit(&self.folder, &self.catalogs, catalog, edit)
  }

  /// The KeyID with which this node publishes in `catalog`, or asks its owner
  /// to let it. The key is made on first use and stays in the store folder.
  pub fn signer_key(&self, catalog: CatalogId) -> Result<KeyId, NodeError> {
    let _changing = self.changing();
    editing::signer_key(&self.folder, &self.catalogs, catalog)
  }

  /// Lets the node that holds the key `key` publish in `catalog`, which this
  /// node owns. `label` says whose it is.
  pub fn add_signer(&self, catalog: CatalogId, key: KeyId, label: String) -> Result<(), NodeError> {
    let _changing = self.changing();
    editing::add_signer(&self.folder, &self.catalogs, catalog, key, label)
  }

  /// Stops `key` from publishing in `catalog`. What it published up to the
  /// version this node holds stays, unless `discard` is set.
  pub fn revoke_signer(
    &self,
    catalog: CatalogId,
    key: KeyId,
    discard: bool,
  ) -> Result<(), NodeError> {
    let _changing = self.changing();
    editing::revoke_signer(&self.folder, &self.catalogs, catalog, key, discard)
  }

  /// Asks to own `catalog`, which another node owns: writes a request for its
  /// owner to the new file `out` and returns the KeyID of the key that asks.
  /// See [`Publisher::owner_request`].
  pub fn request_owner(
    &self,
    catalog: CatalogId,
    out: &Path,
    next_recovery: impl Into<NewRecovery>,
  ) -> Result<KeyId, NodeError> {
    let (key, request) = self.owner_request(catalog, next_recovery)?;
    ownership::write_request(out, &request)?;
    Ok(key)
  }

  /// Makes a request to own `catalog` and returns it with the KeyID of the key
  /// that asks. The key stays in the store folder. `next_recovery` is the
  /// recovery key that counts once the owner hands the catalog over.
  pub fn owner_request(
    &self,
    catalog: CatalogId,
    next_recovery: impl Into<NewRecovery>,
  ) -> Result<(KeyId, Vec<u8>), NodeError> {
    let _changing = lock(&self.changing);
    ownership::request(&self.folder, &self.catalogs, catalog, &next_recovery.into())
  }

  /// Hands `catalog`, which this node owns, to the node that made
  /// `request`, whose key is `key`. This node can no longer
  /// publish in it; what it published stays. The recovery key
  /// `recovery` is spent, and the new owner holds the next one.
  pub fn transfer_owner(
    &self,
    catalog: CatalogId,
    request: impl Into<Given>,
    key: KeyId,
    recovery: impl Into<Given>,
  ) -> Result<(), NodeError> {
    let _changing = lock(&self.changing);
    ownership::transfer(
      &self.folder,
      &self.catalogs,
      catalog,
      &request.into(),
      key,
      &recovery.into(),
    )
  }

  /// Gives `catalog` a new owner key on this node, such as after the old one
  /// was lost, stolen or read by someone who left, with the recovery key
  /// `recovery`. The catalog continues from the
  /// version this node holds, with a new owner key in the store folder in
  /// place of the old one. The recovery key is spent; `next_recovery`
  /// is the next one.
  pub fn recover_catalog(
    &self,
    catalog: CatalogId,
    recovery: impl Into<Given>,
    next_recovery: impl Into<NewRecovery>,
  ) -> Result<(), NodeError> {
    let _changing = lock(&self.changing);
    ownership::recover(
      &self.folder,
      &self.catalogs,
      catalog,
      &recovery.into(),
      &next_recovery.into(),
    )
  }

  /// Publishes `file` in `catalog`: computes its layout with the coding and
  /// compression parameters of the catalog's header, keeps one whole copy in
  /// the store, from which the node serves its shards, and signs a new
  /// version of the node's branch with the record. Returns the file's
  /// ContentID.
  pub fn publish_file(
    &self,
    catalog: CatalogId,
    file: &Path,
    info: FileInfo,
  ) -> Result<ContentId, NodeError> {
    self.publish(catalog, file, info, &Placing::default())
  }

  /// Publishes `file` as [`Publisher::publish_file`] does, placed as
  /// `placing` says.
  pub fn publish(
    &self,
    catalog: CatalogId,
    file: &Path,
    info: FileInfo,
    placing: &Placing,
  ) -> Result<ContentId, NodeError> {
    let new = NewFile {
      file: file.to_path_buf(),
      content: None,
      info,
      placing: placing.clone(),
    };
    self
      .publish_all(catalog, vec![new])?
      .pop()
      .unwrap_or_else(|| Err(NodeError::Unavailable("no file was published".into())))
  }

  /// Publishes `files` as [`Publisher::publish`] does each, and signs one
  /// version of the node's branch with all their records. Returns the
  /// ContentID of each file, or what kept it from being published, which
  /// leaves the others alone.
  pub fn publish_all(
    &self,
    catalog: CatalogId,
    files: Vec<NewFile>,
  ) -> Result<Vec<Result<ContentId, NodeError>>, NodeError> {
    let head = self
      .catalogs
      .head(&catalog)?
      .ok_or_else(|| NodeError::Unavailable(format!("no head kept for catalog {catalog}")))?;
    let (verified, roots) = head.verify()?;
    // A node that cannot sign finds out before it reads the files.
    let key = PublicKey::of(&ownership::signing_key(&self.folder, &verified)?);
    if verified.header.kind != CatalogKind::Content {
      return Err(NodeError::Refused(format!(
        "catalog {catalog} lists {}, not files",
        listed_in(verified.header.kind)
      )));
    }
    let root = roots.iter().find(|root| root.signer == key);
    let prepared = parallel::map(self.threads(), &files, |new| {
      self.prepare(catalog, &verified.header.defaults, root, new)
    });
    let _changing = lock(&self.changing);
    let mut published = Vec::with_capacity(prepared.len());
    // Held until the head with their records is kept.
    let mut arriving = Vec::new();
    update_branch::<Record>(&self.folder, &self.catalogs, catalog, |branch| {
      for prepared in prepared {
        published.push(prepared.and_then(|prepared| {
          let content = list(branch, prepared.record, prepared.unpublish_replaced)?;
          arriving.push(prepared.arriving);
          Ok(content)
        }));
      }
      Ok(!arriving.is_empty())
    })?;
    Ok(published)
  }

  /// Computes the layout of a file with the coding and compression of the
  /// catalog's `defaults` and its own placing, and brings it into the store.
  /// `root` is the node's current branch version.
  fn prepare(
    &self,
    catalog: CatalogId,
    defaults: &PublisherParams,
    root: Option<&BranchRoot>,
    new: &NewFile,
  ) -> Result<Prepared, NodeError> {
    self.check_running()?;
    let (file, placing) = (new.file.as_path(), &new.placing);
    let store_error = |e: kimquy_store::StoreError| NodeError::Unavailable(e.to_string());
    let content_id = match new.content {
      Some(content) => content,
      None => ContentId::of_file(file)?,
    };
    if self.blocks(&content_id) {
      return Err(NodeError::Refused(format!(
        "{content_id} is on this node's blocklist"
      )));
    }
    let arriving = Arriving::new(&self.arriving, content_id);
    // A file this node published keeps its layout, whose shards are held.
    let listed = match root {
      Some(root) => tree::get(&self.catalogs.nodes(), &root.records, &content_id.0)?
        .map(|bytes| Record::decode(&bytes))
        .transpose()?,
      None => None,
    };
    let kept = match listed {
      Some(record) => self
        .store
        .layout(content_id)
        .map_err(store_error)?
        .filter(|layout| layout.id().is_ok_and(|kept| kept == record.layout_id)),
      None => None,
    };
    let params = placing.encoding.over(defaults);
    let options = encode_options(&params);
    let coding = kept
      .as_ref()
      .map_or(options.coding, |layout| layout.params());
    let replication = replication_of(&placing.encoding, coding)?;
    let layout = if let Some(layout) = kept {
      layout
    } else {
      let scratch = self.folder.join("tmp");
      fs::create_dir_all(&scratch)?;
      let stored_path = temporary_in(&scratch);
      let encoded = encode_file(
        file,
        &stored_path,
        &options,
        &mut LayoutOnly(Arc::clone(&self.stopping)),
      );
      let _ = fs::remove_file(&stored_path);
      Arc::new(
        encoded
          .map_err(|e| NodeError::Unavailable(e.to_string()))?
          .layout,
      )
    };
    if layout.content_id() != content_id {
      return Err(NodeError::Unavailable(format!(
        "{} changed while it was published",
        file.display()
      )));
    }
    let layout_id = self.store.put_layout(&layout).map_err(store_error)?;
    let (owner, info) = (Owner(catalog.0), new.info.clone());
    if placing.link {
      self
        .store
        .link_whole_file(owner, content_id, file)
        .map_err(store_error)?;
    } else {
      let path = Path::new(&info.path);
      let kept = if placing.adopt {
        self.store.adopt_whole_file(owner, content_id, file, path)
      } else {
        self.store.pin_whole_file(owner, content_id, file, path)
      };
      kept.map_err(store_error)?;
    }
    let mut sources = info.sources;
    if params.create_torrent.unwrap_or(true) {
      let btih = torrent_file(&self.folder, content_id, file, layout.piece_size())?.btih();
      if !sources.iter().any(|s| s.scheme == "btih" && s.id == btih) {
        sources.push(SourceRef {
          scheme: "btih".into(),
          id: btih,
        });
      }
    }
    let media_type = info
      .media_type
      .unwrap_or_else(|| guess_media_type(&info.path).into());
    Ok(Prepared {
      record: Record {
        content_id,
        layout_id,
        size: layout.original_len(),
        media_type,
        path: info.path,
        title: info.title,
        authors: vec![],
        date: None,
        language: None,
        description: None,
        identifiers: Default::default(),
        sources,
        license: info.license,
        attribution: info.attribution,
        replication,
        replaces: placing.replaces.filter(|old| *old != content_id),
        added: 0,
        time: 0,
        extensions: vec![],
      },
      unpublish_replaced: placing.unpublish_replaced,
      arriving,
    })
  }

  /// Releases from the store the files it keeps for `catalog` that the
  /// catalog does not list, and returns how many. It waits for a version
  /// being signed and compares with the catalog as it is then, and leaves
  /// alone files whose records wait to be signed. Blocks, so it is called
  /// from a blocking thread.
  pub(crate) fn release_unlisted(&self, catalog: CatalogId) -> Result<usize, NodeError> {
    let store_error = |e: kimquy_store::StoreError| NodeError::Unavailable(e.to_string());
    let _changing = lock(&self.changing);
    let Some((_, view)) = self.catalogs.view::<Record>(&catalog)? else {
      return Ok(0);
    };
    let owner = Owner(catalog.0);
    let mut released = 0;
    for content in self.store.owned_by(owner).map_err(store_error)? {
      let arriving = lock(&self.arriving).contains_key(&content);
      if view.get(&content.0).is_none() && !arriving {
        self.store.release(owner, content).map_err(store_error)?;
        released += 1;
      }
    }
    Ok(released)
  }

  /// Whether the node's blocklist holds `content`.
  pub(crate) fn blocks(&self, content: &ContentId) -> bool {
    self.blocklist.contains(content)
  }

  /// Whether this node holds a key that signs `catalog`.
  pub(crate) fn signs(&self, catalog: CatalogId) -> bool {
    // Most catalogs a node knows have no key here, which costs no signature
    // check to tell.
    if !ownership::has_keys(&self.folder, &catalog) {
      return false;
    }
    let found = || {
      let verified = self.catalogs.head(&catalog).ok()??.verify().ok()?.0;
      ownership::find_key(&self.folder, &verified).ok()?
    };
    found().is_some()
  }

  /// The publisher parameters `catalog` sets for its files.
  pub(crate) fn defaults(&self, catalog: CatalogId) -> Result<PublisherParams, NodeError> {
    let head = self
      .catalogs
      .head(&catalog)?
      .ok_or_else(|| NodeError::Unavailable(format!("no head kept for catalog {catalog}")))?;
    Ok(head.verify()?.0.header.defaults.clone())
  }

  /// The current branch of the node's signer in `catalog`, which holds what
  /// this node published there.
  pub fn branch(&self, catalog: CatalogId) -> Result<Branch, NodeError> {
    let head = self
      .catalogs
      .head(&catalog)?
      .ok_or_else(|| NodeError::Unavailable(format!("no head kept for catalog {catalog}")))?;
    let (verified, roots) = head.verify()?;
    let key = PublicKey::of(&ownership::signing_key(&self.folder, &verified)?);
    match roots.iter().find(|r| r.signer == key) {
      Some(root) => Ok(Branch::load(&self.catalogs.nodes(), root)?),
      None => Ok(Branch::new()),
    }
  }

  /// Removes a file from `catalog` with a signed tombstone.
  pub fn unpublish_file(
    &self,
    catalog: CatalogId,
    content: ContentId,
    reason: RemovalReason,
    note: Option<String>,
  ) -> Result<(), NodeError> {
    let _changing = lock(&self.changing);
    unpublish_file(&self.folder, &self.catalogs, catalog, content, reason, note)
  }
}

/// Seconds since the Unix epoch.
pub(crate) fn now() -> u64 {
  SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_or(0, |d| d.as_secs())
}

/// The encoding a catalog's publisher parameters ask for; built-in defaults
/// fill what they leave unset.
pub(crate) fn encode_options(params: &PublisherParams) -> EncodeOptions {
  let defaults = EncodeOptions::default();
  let compression = defaults.compression;
  EncodeOptions {
    coding: params.coding.unwrap_or(defaults.coding),
    block_size: match params.block_size {
      None | Some(BlockChoice::Auto) => None,
      Some(BlockChoice::Fixed(size)) => Some(size),
    },
    compression: CompressionOptions {
      choice: match params.compression_codec {
        None => compression.choice,
        Some(CompressionCodec::Auto) => CodecChoice::Auto,
        Some(CompressionCodec::None) => CodecChoice::None,
        Some(CompressionCodec::Zstd) => CodecChoice::Zstd,
      },
      level: params.compression_level.unwrap_or(compression.level),
      min_saving_percent: params
        .compression_min_saving
        .unwrap_or(compression.min_saving_percent),
    },
  }
}

/// Keeps nothing: encoding a published file only computes its layout, since
/// the node serves shards from the whole file. Encoding ends early once the
/// flag is set.
#[derive(Default)]
pub(crate) struct LayoutOnly(Arc<AtomicBool>);

impl ShardSink for LayoutOnly {
  fn put(&mut self, _: ShardId, _: &[u8]) -> io::Result<()> {
    if self.0.load(Ordering::Relaxed) {
      return Err(io::Error::other("the node is stopping"));
    }
    Ok(())
  }
}

/// Lists `record`'s file in `branch`, and with `unpublish_replaced` unlists
/// the version it replaces.
fn list(
  branch: &mut BranchEdit<'_, FolderNodes, Record>,
  mut record: Record,
  unpublish_replaced: bool,
) -> Result<ContentId, kimquy_catalog::CatalogError> {
  let content = record.content_id;
  record.time = change_time(branch, &content.0)?;
  record.added = branch
    .entry(&content.0)?
    .map_or(record.time, |old| old.added);
  let replaced = record.replaces.filter(|_| unpublish_replaced);
  branch.add(record)?;
  if let Some(old) = replaced {
    let time = change_time(branch, &old.0)?;
    branch.remove(Tombstone {
      key: old.0,
      reason: RemovalReason::Superseded,
      note: None,
      time,
      extensions: vec![],
    })?;
  }
  Ok(content)
}

/// The replication parameters a record carries for a file placed with
/// `placing`, checked against the file's coding.
fn replication_of(
  placing: &PublisherParams,
  coding: CodingParams,
) -> Result<PublisherParams, NodeError> {
  let replication = PublisherParams {
    healing_threshold: placing.healing_threshold,
    ..PublisherParams::default()
  };
  if let Some(threshold) = replication.healing_threshold {
    coding
      .check_heal_threshold(usize::from(threshold))
      .map_err(|e| NodeError::Config(e.to_string()))?;
    replication
      .encode()
      .map_err(|e| NodeError::Config(e.to_string()))?;
  }
  Ok(replication)
}

/// The folder in the store that keeps the torrents of whole files.
pub(crate) const TORRENTS_FOLDER: &str = "torrents";

/// The infohash, in hexadecimal, of the torrent the store folder keeps for
/// `content`, if it keeps one.
pub(crate) fn kept_torrent(store_folder: &Path, content: ContentId) -> Option<String> {
  let kept = store_folder.join(TORRENTS_FOLDER).join(content.to_string());
  fs::read(kept)
    .ok()
    .and_then(Torrent::from_bytes)
    .map(|t| t.btih())
}

/// The torrent of `file`, whose ContentID is `content`: kept in the store
/// folder, or created from the file and kept. A torrent depends only on the
/// file's bytes and the size of its pieces, so a kept one of that size stays
/// valid.
pub(crate) fn torrent_file(
  store_folder: &Path,
  content: ContentId,
  file: &Path,
  piece_size: BlockSize,
) -> Result<Torrent, NodeError> {
  let kept = store_folder.join(TORRENTS_FOLDER).join(content.to_string());
  if let Some(torrent) = fs::read(&kept).ok().and_then(Torrent::from_bytes)
    && torrent.piece_size() == Some(piece_size)
  {
    return Ok(torrent);
  }
  let torrent = torrent_of_file(file, &content.to_string(), piece_size)?;
  replace_file(&kept, &torrent.bytes)?;
  Ok(torrent)
}

fn unpublish_file(
  store_folder: &Path,
  catalogs: &Catalogs,
  catalog: CatalogId,
  content: ContentId,
  reason: RemovalReason,
  note: Option<String>,
) -> Result<(), NodeError> {
  let tombstone = Tombstone {
    key: content.0,
    reason,
    note,
    time: 0,
    extensions: vec![],
  };
  update_branch::<Record>(store_folder, catalogs, catalog, |branch| {
    let mut tombstone = tombstone;
    tombstone.time = change_time(branch, &content.0)?;
    branch.remove(tombstone)?;
    Ok(true)
  })
}

/// Applies `change` to the signer's current branch and keeps the head with
/// the new branch version. A `change` that returns `false` changed nothing,
/// and no version is signed.
pub(crate) fn update_branch<E: Entry>(
  store_folder: &Path,
  catalogs: &Catalogs,
  catalog: CatalogId,
  change: impl FnOnce(&mut BranchEdit<'_, FolderNodes, E>) -> Result<bool, kimquy_catalog::CatalogError>,
) -> Result<(), NodeError> {
  let head = catalogs
    .head(&catalog)?
    .ok_or_else(|| NodeError::Unavailable(format!("no head kept for catalog {catalog}")))?;
  let (verified, roots) = head.verify()?;
  if verified.header.kind != E::KIND {
    return Err(NodeError::Refused(format!(
      "catalog {catalog} lists {}, not {}",
      listed_in(verified.header.kind),
      listed_in(E::KIND)
    )));
  }
  let signer = ownership::signing_key(store_folder, &verified)?;
  let key = PublicKey::of(&signer);
  let current = roots.iter().find(|r| r.signer == key);
  let mut nodes = catalogs.nodes();
  let mut branch = BranchEdit::new(&mut nodes, current)?;
  if !change(&mut branch)? {
    return Ok(());
  }
  let seq = current.map_or(1, |r| r.seq + 1);
  let root = branch.commit(&signer, catalog, seq, now())?;
  let others = roots.iter().filter(|r| r.signer != key);
  catalogs.merge_head(&CatalogHead::new(
    &verified,
    head.genesis.clone(),
    others.chain([&root]),
  ))?;
  Ok(())
}

/// What a catalog of `kind` lists, for messages.
fn listed_in(kind: CatalogKind) -> &'static str {
  match kind {
    CatalogKind::Content => "files",
    CatalogKind::Directory => "catalogs",
    CatalogKind::Blocklist => "blocked files",
  }
}

/// The time of a new change to `key`: now, or one second after the key's
/// last change in the branch, so changes made within one second keep their order.
pub(crate) fn change_time<E: Entry>(
  branch: &BranchEdit<'_, FolderNodes, E>,
  key: &Key,
) -> Result<u64, kimquy_catalog::CatalogError> {
  let entry = branch.entry(key)?.map(|e| e.time());
  let tombstone = branch.tombstone(key)?.map(|t| t.time);
  Ok(match entry.max(tombstone) {
    Some(last) => now().max(last + 1),
    None => now(),
  })
}

/// A MIME type from a file name's extension.
fn guess_media_type(path: &str) -> &'static str {
  let extension = path
    .rsplit_once('.')
    .map(|(_, e)| e.to_ascii_lowercase())
    .unwrap_or_default();
  match extension.as_str() {
    "txt" | "md" => "text/plain",
    "html" | "htm" => "text/html",
    "pdf" => "application/pdf",
    "epub" => "application/epub+zip",
    "json" => "application/json",
    "xml" => "application/xml",
    "csv" => "text/csv",
    "jpg" | "jpeg" => "image/jpeg",
    "png" => "image/png",
    "svg" => "image/svg+xml",
    "mp3" => "audio/mpeg",
    "ogg" => "audio/ogg",
    "mp4" => "video/mp4",
    "webm" => "video/webm",
    "zip" => "application/zip",
    _ => "application/octet-stream",
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::NodeConfig;

  #[test]
  fn a_file_whose_record_waits_to_be_signed_stays_in_the_store()
  -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let catalogs = Catalogs::open(folder.path())?;
    let store = Arc::new(Store::open(folder.path())?);
    let blocklist = Arc::new(Blocklist::load(&NodeConfig::parse("")?, &catalogs)?);
    let publisher = Publisher::new(folder.path(), Arc::clone(&store), catalogs, blocklist);
    let catalog = publisher.create_catalog(
      "Thư viện",
      "takedown@example.org",
      PublisherParams::default(),
      &folder.path().join("recovery.key"),
    )?;
    let file = folder.path().join("kieu.txt");
    fs::write(&file, "Trăm năm trong cõi người ta")?;
    let scratch = folder.path().join("scratch");
    let layout = encode_file(
      &file,
      &scratch,
      &EncodeOptions::default(),
      &mut LayoutOnly::default(),
    )?
    .layout;
    let content = layout.content_id();

    let arriving = Arriving::new(&publisher.arriving, content);
    store.put_layout(&layout)?;
    store.pin_whole_file(Owner(catalog.0), content, &file, Path::new("kieu.txt"))?;
    assert_eq!(publisher.release_unlisted(catalog)?, 0);
    assert!(store.whole_file_path(content)?.is_some());

    drop(arriving);
    assert_eq!(publisher.release_unlisted(catalog)?, 1);
    assert!(store.whole_file_path(content)?.is_none());
    Ok(())
  }
}
