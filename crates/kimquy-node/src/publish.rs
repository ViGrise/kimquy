//! The publish API: creating catalogs and putting files in them, signed and
//! licensed. Content enters the network only this way or through a publish
//! folder (runtime invariant 7).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use kimquy_bittorrent::{Torrent, torrent_of_file};
use kimquy_catalog::{
  Branch, CatalogHead, CatalogId, CatalogKind, CompressionCodec, Entry, KeyId, License, PublicKey,
  PublisherParams, Record, RemovalReason, SourceRef, Tombstone,
};
use kimquy_content::{CodecChoice, CompressionOptions, ContentId, replace_file};
use kimquy_erasure::{CodingParams, EncodeOptions, LayoutRecord, ShardId, ShardSink, encode_file};
use kimquy_store::{Owner, Store};

use crate::{Blocklist, CatalogEdit, Catalogs, ListingInfo, NodeError, editing, lock, ownership};

/// How a published file is encoded and kept, and which earlier version it
/// replaces.
#[derive(Debug, Clone, Default)]
pub struct Placing {
  /// Coding and compression parameters that lie over the catalog's.
  pub encoding: PublisherParams,
  /// Serve the file from where it is, such as a publish folder, instead of
  /// keeping a copy in the store.
  pub link: bool,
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
    /// New file for the recovery key.
    recovery_out: PathBuf,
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
  /// Hands a catalog to a new owner key; see [`Publisher::rotate_owner`].
  RotateOwner {
    /// The catalog.
    catalog: CatalogId,
  },
  /// Takes a catalog back; see [`Publisher::recover_catalog`].
  RecoverCatalog {
    /// The catalog.
    catalog: CatalogId,
    /// The file of its recovery key.
    recovery: PathBuf,
    /// New file for the next recovery key.
    next_recovery_out: PathBuf,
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
  /// Lists what the store keeps of the files content catalogs list, one
  /// page at a time; see [`crate::Listing`].
  StoreList {
    /// Only this catalog.
    catalog: Option<CatalogId>,
    /// The last file of the page before, to list the files after it.
    after: Option<(CatalogId, ContentId)>,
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

/// What a [`Request`] made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
  /// The catalog that was created or changed.
  Catalog(CatalogId),
  /// The key with which this node publishes in a catalog.
  Key(KeyId),
  /// The published file.
  Content(ContentId),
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
  /// A catalog's holders and durability.
  Status(crate::CatalogStatus),
  /// Catalogs that need holders.
  Needs(Vec<crate::Need>),
  /// The state of each publish folder.
  Folders(Vec<crate::FolderReport>),
  /// A page of the store's listing.
  Listing(crate::Listing),
  /// What a reindex found.
  Reindexed(kimquy_store::ReindexReport),
  /// The changed options that take effect after a restart.
  Reloaded(Vec<String>),
  /// The node is asked to restart.
  Restarting,
}

/// Applies changes to the catalogs published from one store folder, one at
/// a time: each change reads the signer's branch and signs its next version.
#[derive(Clone)]
pub struct Publisher {
  folder: PathBuf,
  store: Arc<Store>,
  catalogs: Catalogs,
  blocklist: Arc<Blocklist>,
  changing: Arc<Mutex<()>>,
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
    }
  }

  /// Creates a catalog whose owner key, used as its only signer, stays in
  /// the store folder, with `defaults` signed into its header, and writes
  /// its recovery key to `recovery_out`, a new file the operator moves
  /// offline. Returns the CatalogID.
  pub fn create_catalog(
    &self,
    name: &str,
    contact: &str,
    defaults: PublisherParams,
    recovery_out: &Path,
  ) -> Result<CatalogId, NodeError> {
    self.create(CatalogKind::Content, name, contact, defaults, recovery_out)
  }

  /// Creates a catalog of `kind`; see [`Publisher::create_catalog`].
  pub fn create(
    &self,
    kind: CatalogKind,
    name: &str,
    contact: &str,
    defaults: PublisherParams,
    recovery_out: &Path,
  ) -> Result<CatalogId, NodeError> {
    let _changing = self.changing();
    ownership::create(
      &self.folder,
      &self.catalogs,
      kind,
      name,
      contact,
      defaults,
      recovery_out,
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

  /// Hands `catalog` to a new owner key, which replaces the old one in the
  /// store folder. What the node published stays in the catalog.
  pub fn rotate_owner(&self, catalog: CatalogId) -> Result<(), NodeError> {
    let _changing = lock(&self.changing);
    ownership::rotate(&self.folder, &self.catalogs, catalog)
  }

  /// Takes `catalog` back after its owner key was lost or stolen, with the
  /// recovery key in the file `recovery`. The catalog continues from the
  /// version this node holds, with a new owner key in the store folder in
  /// place of the old one. The recovery key is spent; the next one goes to
  /// `next_recovery_out`, a new file the operator moves offline.
  pub fn recover_catalog(
    &self,
    catalog: CatalogId,
    recovery: &Path,
    next_recovery_out: &Path,
  ) -> Result<(), NodeError> {
    let _changing = lock(&self.changing);
    ownership::recover(
      &self.folder,
      &self.catalogs,
      catalog,
      recovery,
      next_recovery_out,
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
    let content = ContentId::of_file(file)?;
    if self.blocks(&content) {
      return Err(NodeError::Refused(format!(
        "{content} is on this node's blocklist"
      )));
    }
    let _changing = lock(&self.changing);
    // A file this node published keeps its layout, whose shards are held.
    let listed = self
      .branch(catalog)?
      .entries()
      .get(&content.0)
      .map(|record| record.layout_id);
    let kept = match listed {
      Some(id) => self
        .store
        .layout(content)
        .map_err(|e| NodeError::Unavailable(e.to_string()))?
        .filter(|layout| layout.id().is_ok_and(|kept| kept == id)),
      None => None,
    };
    publish_file(self, catalog, (file, content), kept, info, placing)
  }

  /// Releases from the store the files it keeps for `catalog` that the
  /// catalog does not list, and returns how many. A file enters the store
  /// before its record is signed, so this waits for changes under way and
  /// compares with the catalog as it is then. Blocks, so it is called from a
  /// blocking thread.
  pub(crate) fn release_unlisted(&self, catalog: CatalogId) -> Result<usize, NodeError> {
    let store_error = |e: kimquy_store::StoreError| NodeError::Unavailable(e.to_string());
    let _changing = lock(&self.changing);
    let Some((_, view)) = self.catalogs.view::<Record>(&catalog)? else {
      return Ok(0);
    };
    let owner = Owner(catalog.0);
    let mut released = 0;
    for content in self.store.owned_by(owner).map_err(store_error)? {
      if view.get(&content.0).is_none() {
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
/// the node serves shards from the whole file.
pub(crate) struct LayoutOnly;

impl ShardSink for LayoutOnly {
  fn put(&mut self, _: ShardId, _: &[u8]) -> io::Result<()> {
    Ok(())
  }
}

fn publish_file(
  publisher: &Publisher,
  catalog: CatalogId,
  (file, content_id): (&Path, ContentId),
  kept: Option<Arc<LayoutRecord>>,
  info: FileInfo,
  placing: &Placing,
) -> Result<ContentId, NodeError> {
  let Publisher {
    folder: store_folder,
    store,
    catalogs,
    ..
  } = publisher;
  let scratch = store_folder.join("tmp");
  fs::create_dir_all(&scratch)?;
  let stored_path = scratch.join(format!("publish-{}", now()));
  let head = catalogs
    .head(&catalog)?
    .ok_or_else(|| NodeError::Unavailable(format!("no head kept for catalog {catalog}")))?;
  let verified = head.verify()?.0;
  // A node that cannot sign finds out before it reads the file.
  ownership::signing_key(store_folder, &verified)?;
  if verified.header.kind != CatalogKind::Content {
    return Err(NodeError::Refused(format!(
      "catalog {catalog} lists {}, not files",
      listed_in(verified.header.kind)
    )));
  }
  let params = placing.encoding.over(&verified.header.defaults);
  let options = encode_options(&params);
  let coding = kept
    .as_ref()
    .map_or(options.coding, |layout| layout.params());
  let replication = replication_of(&placing.encoding, coding)?;
  let layout = if let Some(layout) = kept {
    layout
  } else {
    let encoded = encode_file(file, &stored_path, &options, &mut LayoutOnly);
    let _ = fs::remove_file(&stored_path);
    let encoded = encoded.map_err(|e| NodeError::Unavailable(e.to_string()))?;
    Arc::new(encoded.layout)
  };
  if layout.content_id() != content_id {
    return Err(NodeError::Unavailable(format!(
      "{} changed while it was published",
      file.display()
    )));
  }
  let store_error = |e: kimquy_store::StoreError| NodeError::Unavailable(e.to_string());
  let layout_id = store.put_layout(&layout).map_err(store_error)?;
  if placing.link {
    store
      .link_whole_file(Owner(catalog.0), content_id, file)
      .map_err(store_error)?;
  } else {
    store
      .pin_whole_file(Owner(catalog.0), content_id, file, Path::new(&info.path))
      .map_err(store_error)?;
  }

  let mut info = info;
  if params.create_torrent.unwrap_or(true) {
    let torrent = torrent_file(store_folder, content_id, file)?;
    let btih = torrent.btih();
    if !info
      .sources
      .iter()
      .any(|s| s.scheme == "btih" && s.id == btih)
    {
      info.sources.push(SourceRef {
        scheme: "btih".into(),
        id: btih,
      });
    }
  }
  let media_type = info
    .media_type
    .unwrap_or_else(|| guess_media_type(&info.path).into());
  let record = Record {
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
    sources: info.sources,
    license: info.license,
    attribution: info.attribution,
    replication,
    replaces: placing.replaces.filter(|old| *old != content_id),
    added: 0,
    time: 0,
    extensions: vec![],
  };
  update_branch::<Record>(store_folder, catalogs, catalog, |branch| {
    let mut record = record;
    record.time = change_time(branch, &content_id.0);
    record.added = branch
      .entries()
      .get(&content_id.0)
      .map_or(record.time, |old| old.added);
    let replaced = record.replaces.filter(|_| placing.unpublish_replaced);
    branch.add(record)?;
    if let Some(old) = replaced {
      branch.remove(Tombstone {
        key: old.0,
        reason: RemovalReason::Superseded,
        note: None,
        time: change_time(branch, &old.0),
        extensions: vec![],
      })?;
    }
    Ok(())
  })?;
  Ok(content_id)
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
/// file's bytes, so a kept one stays valid.
pub(crate) fn torrent_file(
  store_folder: &Path,
  content: ContentId,
  file: &Path,
) -> Result<Torrent, NodeError> {
  let kept = store_folder.join(TORRENTS_FOLDER).join(content.to_string());
  if let Some(torrent) = fs::read(&kept).ok().and_then(Torrent::from_bytes) {
    return Ok(torrent);
  }
  let torrent = torrent_of_file(file, &content.to_string())?;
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
    tombstone.time = change_time(branch, &content.0);
    branch.remove(tombstone)
  })
}

/// Loads the signer's current branch, applies `change`, and keeps the head
/// with the new branch version.
pub(crate) fn update_branch<E: Entry>(
  store_folder: &Path,
  catalogs: &Catalogs,
  catalog: CatalogId,
  change: impl FnOnce(&mut Branch<E>) -> Result<(), kimquy_catalog::CatalogError>,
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
  let mut branch = match current {
    Some(root) => Branch::load(&catalogs.nodes(), root)?,
    None => Branch::new(),
  };
  change(&mut branch)?;
  let seq = current.map_or(1, |r| r.seq + 1);
  let root = branch.commit(&mut catalogs.nodes(), &signer, catalog, seq, now())?;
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
pub(crate) fn change_time<E: Entry>(branch: &Branch<E>, key: &[u8; 32]) -> u64 {
  let entry = branch.entries().get(key).map(|e| e.time());
  let tombstone = branch.tombstones().get(key).map(|t| t.time);
  match entry.max(tombstone) {
    Some(last) => now().max(last + 1),
    None => now(),
  }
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
