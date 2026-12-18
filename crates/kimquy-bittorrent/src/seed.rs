//! Seeding: the client serves the torrents of whole files the node keeps,
//! read where they are through a storage that never writes or deletes.

use std::collections::HashSet;
use std::fs::File;
use std::io::IoSlice;
use std::path::{Path, PathBuf};

use kimquy_sources::SourceError;
use librqbit::api::TorrentIdOrHash;
use librqbit::dht::Id20;
use librqbit::storage::{BoxStorageFactory, StorageFactory, StorageFactoryExt, TorrentStorage};
use librqbit::{AddTorrent, AddTorrentOptions, ManagedTorrentShared, TorrentMetadata};

use crate::client::{BitTorrentClient, unavailable};
use crate::torrent::Torrent;

impl BitTorrentClient {
  /// Seeds `torrent` from the file at `path`. The client checks every piece
  /// against the torrent before it serves it, and never changes the file.
  pub async fn seed(&self, torrent: &Torrent, path: &Path) -> Result<(), SourceError> {
    let session = self.session().await?;
    session
      .add_torrent(
        AddTorrent::from_bytes(torrent.bytes.clone()),
        Some(AddTorrentOptions {
          overwrite: true,
          storage_factory: Some(WholeFileStorage::factory(path)),
          ..Default::default()
        }),
      )
      .await
      .map_err(unavailable)?;
    self.seeded().insert(torrent.infohash);
    Ok(())
  }

  /// Stops seeding the torrent `infohash`.
  pub async fn stop_seeding(&self, infohash: [u8; 20]) -> Result<(), SourceError> {
    if !self.seeded().remove(&infohash) {
      return Ok(());
    }
    let session = self.session().await?;
    session
      .delete(TorrentIdOrHash::Hash(Id20::new(infohash)), false)
      .await
      .map_err(unavailable)
  }

  /// The infohashes the client seeds.
  pub fn seeding(&self) -> HashSet<[u8; 20]> {
    self.seeded().clone()
  }
}

/// Reads a torrent's only file from a path the node keeps. Writes fail and
/// removals do nothing, so seeding never changes the node's files.
#[derive(Clone)]
struct WholeFileStorage {
  path: PathBuf,
}

impl WholeFileStorage {
  fn factory(path: &Path) -> BoxStorageFactory {
    Self {
      path: path.to_path_buf(),
    }
    .boxed()
  }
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
