//! Seeding: the client serves the torrents of files the node keeps, whole
//! or in pieces, through storages that never write or delete.

use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::io::{self, IoSlice};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kimquy_content::BlockSize;
use kimquy_sources::SourceError;
use librqbit::api::TorrentIdOrHash;
use librqbit::dht::Id20;
use librqbit::storage::{BoxStorageFactory, StorageFactory, StorageFactoryExt, TorrentStorage};
use librqbit::{
  AddTorrent, AddTorrentOptions, AddTorrentResponse, ListOnlyResponse, ManagedTorrentShared,
  TorrentMetadata,
};

use crate::client::{BitTorrentClient, unavailable};
use crate::identifier::infohash_of;
use crate::torrent::Torrent;

/// What the client seeds of a torrent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Share {
  /// The whole file.
  Whole,
  /// These pieces of it.
  Pieces(BTreeSet<u32>),
}

/// Reads one of the pieces a node holds, by its number in the torrent.
pub type PieceReader = Arc<dyn Fn(u32) -> io::Result<Vec<u8>> + Send + Sync>;

/// A torrent that is open.
#[derive(Debug, Clone)]
pub struct Swarm {
  /// Its infohash.
  pub infohash: [u8; 20],
  /// Whether the client seeds it; otherwise it reads it.
  pub seeded: bool,
  /// Bytes received since it was opened.
  pub received: u64,
  /// Bytes sent.
  pub sent: u64,
  /// The peers connected.
  pub peers: Vec<SwarmPeer>,
}

/// A peer of a [`Swarm`].
#[derive(Debug, Clone)]
pub struct SwarmPeer {
  /// Its address.
  pub address: SocketAddr,
  /// The program it says it runs.
  pub client: Option<String>,
  /// Bytes received from it.
  pub received: u64,
  /// Bytes sent to it.
  pub sent: u64,
}

impl BitTorrentClient {
  /// Seeds `torrent` from the file at `path`. The client checks every piece
  /// against the torrent before it serves it, and never changes the file.
  pub async fn seed(&self, torrent: &Torrent, path: &Path) -> Result<(), SourceError> {
    let storage = WholeFileStorage {
      path: path.to_path_buf(),
    };
    self.share(torrent, storage.boxed(), Share::Whole).await
  }

  /// Seeds the pieces `held` of `torrent`, read with `read`. The client
  /// checks each against the torrent before it serves it, and downloads
  /// none of the others.
  pub async fn seed_pieces(
    &self,
    torrent: &Torrent,
    held: BTreeSet<u32>,
    read: PieceReader,
  ) -> Result<(), SourceError> {
    let piece_size = torrent
      .piece_size()
      .ok_or_else(|| unavailable("the torrent's pieces are no blocks of a file"))?;
    let storage = HeldPieces {
      held: held.clone(),
      piece_len: piece_size.bytes(),
      read,
    };
    self
      .share(torrent, storage.boxed(), Share::Pieces(held))
      .await
  }

  async fn share(
    &self,
    torrent: &Torrent,
    storage: BoxStorageFactory,
    share: Share,
  ) -> Result<(), SourceError> {
    let Ok(_no_read) = self.reading.try_lock() else {
      return Err(unavailable("a source read has a torrent open"));
    };
    let session = self.session().await?;
    session
      .add_torrent(
        AddTorrent::from_bytes(torrent.bytes.clone()),
        Some(AddTorrentOptions {
          // No file is selected for download: the client serves the pieces
          // that pass the first check and asks for none.
          only_files: Some(vec![]),
          storage_factory: Some(storage),
          ..self.add_options()
        }),
      )
      .await
      .map_err(unavailable)?;
    self.seeded().insert(torrent.infohash, share);
    Ok(())
  }

  /// Fetches the torrent `btih` from its swarm, for seeding pieces of a
  /// file of `length` bytes in pieces of `piece_size`. A torrent of other
  /// files or other piece sizes is [`SourceError::Mismatch`].
  pub async fn fetch_torrent(
    &self,
    btih: &str,
    length: u64,
    piece_size: BlockSize,
    timeout: Duration,
  ) -> Result<Torrent, SourceError> {
    let infohash = infohash_of(btih).ok_or_else(|| SourceError::Identifier(btih.into()))?;
    let listed = self.describe(btih, timeout).await?;
    let lengths = listed.info.lengths();
    if listed.info.iter_file_lengths().count() != 1
      || lengths.total_length() != length
      || lengths.default_piece_length() as usize != piece_size.bytes()
    {
      return Err(SourceError::Mismatch);
    }
    // The client adds empty tracker fields before the info dictionary.
    let bytes = &listed.torrent_bytes;
    bytes
      .windows(6)
      .position(|key| key == b"4:info")
      .and_then(|at| Torrent::from_bytes([b"d", &bytes[at..]].concat()))
      .filter(|torrent| torrent.infohash == infohash)
      .ok_or_else(|| unavailable("the torrent's metadata does not match its infohash"))
  }

  /// The metadata of the torrent `btih`, from its swarm.
  pub(crate) async fn describe(
    &self,
    btih: &str,
    timeout: Duration,
  ) -> Result<ListOnlyResponse, SourceError> {
    let session = self.session().await?;
    let options = AddTorrentOptions {
      list_only: true,
      ..self.add_options()
    };
    let magnet = AddTorrent::from_url(format!("magnet:?xt=urn:btih:{btih}"));
    let listed = tokio::time::timeout(timeout, session.add_torrent(magnet, Some(options)))
      .await
      .map_err(|_| unavailable("no peer sent the torrent's metadata in time"))?
      .map_err(unavailable)?;
    match listed {
      AddTorrentResponse::ListOnly(listed) => Ok(listed),
      _ => Err(unavailable("the torrent is already open")),
    }
  }

  /// Options for every torrent: the configured peers are asked first.
  pub(crate) fn add_options(&self) -> AddTorrentOptions {
    AddTorrentOptions {
      overwrite: true,
      initial_peers: (!self.options.peers.is_empty()).then(|| self.options.peers.clone()),
      ..Default::default()
    }
  }

  /// Stops seeding the torrent `infohash`.
  pub async fn stop_seeding(&self, infohash: [u8; 20]) -> Result<(), SourceError> {
    if self.seeded().remove(&infohash).is_none() {
      return Ok(());
    }
    let session = self.session().await?;
    session
      .delete(TorrentIdOrHash::Hash(Id20::new(infohash)), false)
      .await
      .map_err(unavailable)
  }

  /// Bytes the client has sent of the torrent `btih` since it began to seed
  /// it; `None` when it does not.
  pub fn uploaded(&self, btih: &str) -> Option<u64> {
    let infohash = infohash_of(btih)?;
    if !self.seeded().contains_key(&infohash) {
      return None;
    }
    let torrent = self
      .opened()?
      .get(TorrentIdOrHash::Hash(Id20::new(infohash)))?;
    Some(torrent.stats().uploaded_bytes)
  }

  /// The torrents that are open, with their peers.
  pub fn swarms(&self) -> Vec<Swarm> {
    let Some(session) = self.opened() else {
      return Vec::new();
    };
    let open = session.with_torrents(|torrents| {
      torrents
        .map(|(_, torrent)| Arc::clone(torrent))
        .collect::<Vec<_>>()
    });
    let seeded = self.seeding();
    open
      .into_iter()
      .filter_map(|torrent| {
        let infohash = torrent.info_hash().0;
        let live = torrent.live()?;
        let stats = live.stats_snapshot();
        let peers = live.per_peer_stats_snapshot(Default::default()).peers;
        let peers = peers.into_iter().filter_map(|(address, peer)| {
          Some(SwarmPeer {
            address: address.parse().ok()?,
            client: peer.client_name,
            received: peer.counters.fetched_bytes,
            sent: peer.counters.uploaded_bytes,
          })
        });
        Some(Swarm {
          infohash,
          seeded: seeded.contains_key(&infohash),
          received: stats.fetched_bytes,
          sent: stats.uploaded_bytes,
          peers: peers.collect(),
        })
      })
      .collect()
  }

  /// The infohashes the client seeds, with what it seeds of each.
  pub fn seeding(&self) -> HashMap<[u8; 20], Share> {
    self.seeded().clone()
  }
}

/// Reads a torrent's only file from a path the node keeps. Writes fail and
/// removals do nothing, so seeding never changes the node's files.
#[derive(Clone)]
struct WholeFileStorage {
  path: PathBuf,
}

impl StorageFactory for WholeFileStorage {
  type Storage = OpenWholeFile;

  fn create(&self, _: &ManagedTorrentShared, _: &TorrentMetadata) -> anyhow::Result<Self::Storage> {
    Ok(OpenWholeFile {
      path: self.path.clone(),
      file: File::open(&self.path)?,
    })
  }

  fn clone_box(&self) -> BoxStorageFactory {
    self.clone().boxed()
  }
}

struct OpenWholeFile {
  path: PathBuf,
  file: File,
}

impl TorrentStorage for OpenWholeFile {
  fn init(&mut self, _: &ManagedTorrentShared, _: &TorrentMetadata) -> anyhow::Result<()> {
    Ok(())
  }

  fn pread_exact(&self, _file_id: usize, offset: u64, buf: &mut [u8]) -> anyhow::Result<()> {
    read_exact_at(&self.file, offset, buf)?;
    Ok(())
  }

  fn pwrite_all(&self, _: usize, _: u64, _: &[u8]) -> anyhow::Result<()> {
    anyhow::bail!("{} is only seeded", self.path.display())
  }

  fn pwrite_all_vectored(&self, _: usize, _: u64, _: [IoSlice<'_>; 2]) -> anyhow::Result<usize> {
    anyhow::bail!("{} is only seeded", self.path.display())
  }

  fn remove_file(&self, _: usize, _: &Path) -> anyhow::Result<()> {
    Ok(())
  }

  fn remove_directory_if_empty(&self, _: &Path) -> anyhow::Result<()> {
    Ok(())
  }

  fn ensure_file_length(&self, _: usize, length: u64) -> anyhow::Result<()> {
    anyhow::ensure!(
      self.file.metadata()?.len() == length,
      "{} changed length",
      self.path.display()
    );
    Ok(())
  }

  fn take(&self) -> anyhow::Result<Box<dyn TorrentStorage>> {
    Ok(Box::new(Self {
      path: self.path.clone(),
      file: File::open(&self.path)?,
    }))
  }
}

/// Reads the pieces of a torrent's only file that the node holds. Writes
/// fail and removals do nothing.
#[derive(Clone)]
struct HeldPieces {
  held: BTreeSet<u32>,
  piece_len: usize,
  read: PieceReader,
}

impl StorageFactory for HeldPieces {
  type Storage = OpenPieces;

  fn create(&self, _: &ManagedTorrentShared, _: &TorrentMetadata) -> anyhow::Result<Self::Storage> {
    Ok(OpenPieces {
      pieces: self.clone(),
      last: Mutex::default(),
    })
  }

  fn clone_box(&self) -> BoxStorageFactory {
    self.clone().boxed()
  }
}

struct OpenPieces {
  pieces: HeldPieces,
  /// The piece read last. Peers ask for a piece in many small blocks.
  last: Mutex<Option<(u32, Vec<u8>)>>,
}

impl OpenPieces {
  fn copy(&self, piece: u32, within: usize, out: &mut [u8]) -> anyhow::Result<()> {
    if !self.pieces.held.contains(&piece) {
      // The client's first check gives up on a file at the first failed
      // read, so a missing piece reads as zeros, which fail its hash.
      out.fill(0);
      return Ok(());
    }
    let mut last = self.last.lock().unwrap_or_else(|p| p.into_inner());
    if last.as_ref().is_none_or(|(number, _)| *number != piece) {
      *last = Some((piece, (self.pieces.read)(piece)?));
    }
    let bytes = last
      .as_ref()
      .and_then(|(_, bytes)| bytes.get(within..within + out.len()))
      .ok_or_else(|| anyhow::anyhow!("piece {piece} is shorter than the torrent says"))?;
    out.copy_from_slice(bytes);
    Ok(())
  }
}

impl TorrentStorage for OpenPieces {
  fn init(&mut self, _: &ManagedTorrentShared, _: &TorrentMetadata) -> anyhow::Result<()> {
    Ok(())
  }

  fn pread_exact(&self, _: usize, offset: u64, buf: &mut [u8]) -> anyhow::Result<()> {
    let piece_len = self.pieces.piece_len;
    let mut at = offset;
    let mut rest = buf;
    while !rest.is_empty() {
      let within = (at % piece_len as u64) as usize;
      let take = rest.len().min(piece_len - within);
      let (out, after) = rest.split_at_mut(take);
      self.copy(u32::try_from(at / piece_len as u64)?, within, out)?;
      at += take as u64;
      rest = after;
    }
    Ok(())
  }

  fn pwrite_all(&self, _: usize, _: u64, _: &[u8]) -> anyhow::Result<()> {
    anyhow::bail!("held pieces are only seeded")
  }

  fn pwrite_all_vectored(&self, _: usize, _: u64, _: [IoSlice<'_>; 2]) -> anyhow::Result<usize> {
    anyhow::bail!("held pieces are only seeded")
  }

  fn remove_file(&self, _: usize, _: &Path) -> anyhow::Result<()> {
    Ok(())
  }

  fn remove_directory_if_empty(&self, _: &Path) -> anyhow::Result<()> {
    Ok(())
  }

  fn ensure_file_length(&self, _: usize, _: u64) -> anyhow::Result<()> {
    Ok(())
  }

  fn take(&self) -> anyhow::Result<Box<dyn TorrentStorage>> {
    Ok(Box::new(Self {
      pieces: self.pieces.clone(),
      last: Mutex::default(),
    }))
  }
}

#[cfg(unix)]
fn read_exact_at(file: &File, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
  std::os::unix::fs::FileExt::read_exact_at(file, buf, offset)
}

#[cfg(windows)]
fn read_exact_at(file: &File, mut offset: u64, mut buf: &mut [u8]) -> std::io::Result<()> {
  while !buf.is_empty() {
    match std::os::windows::fs::FileExt::seek_read(file, buf, offset)? {
      0 => return Err(std::io::ErrorKind::UnexpectedEof.into()),
      n => {
        buf = &mut buf[n..];
        offset += n as u64;
      }
    }
  }
  Ok(())
}
