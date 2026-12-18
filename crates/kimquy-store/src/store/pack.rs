//! Pack files: short shards appended one after another, each as its hash,
//! its length and its bytes, so a pack can be read back without the index.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use super::Hash;

/// A pack that grows past this size is closed and a new one started.
const PACK_LIMIT: u64 = 64 << 20;

/// Bytes an entry takes before its shard bytes: hash and length.
pub(super) const ENTRY_HEADER: u64 = 32 + 4;

/// Where a packed shard is: pack number, offset of its bytes, length.
pub(super) type PackLocation = (u32, u64, u32);

pub(super) struct Packs {
  dir: PathBuf,
  current: u32,
}

impl Packs {
  pub(super) fn open(dir: PathBuf) -> io::Result<Self> {
    fs::create_dir_all(&dir)?;
    let current = Self::numbers(&dir)?.into_iter().max().unwrap_or(0);
    Ok(Self { dir, current })
  }

  /// Numbers of the pack files in `dir`.
  pub(super) fn numbers(dir: &Path) -> io::Result<Vec<u32>> {
    let mut numbers = Vec::new();
    for entry in fs::read_dir(dir)? {
      let name = entry?.file_name();
      let name = name.to_string_lossy();
      if let Some(n) = name.strip_suffix(".pack").and_then(|n| n.parse().ok()) {
        numbers.push(n);
      }
    }
    Ok(numbers)
  }

  pub(super) fn path(&self, number: u32) -> PathBuf {
    self.dir.join(format!("{number}.pack"))
  }

  /// Appends a shard and returns where its bytes are.
  pub(super) fn append(&mut self, hash: &Hash, shard: &[u8]) -> io::Result<PackLocation> {
    let len = u32::try_from(shard.len()).map_err(io::Error::other)?;
    let size = fs::metadata(self.path(self.current)).map_or(0, |m| m.len());
    if size >= PACK_LIMIT {
      self.current += 1;
    }
    let mut file = OpenOptions::new()
      .create(true)
      .append(true)
      .open(self.path(self.current))?;
    let offset = file.seek(SeekFrom::End(0))? + ENTRY_HEADER;
    let mut entry = Vec::with_capacity(ENTRY_HEADER as usize + shard.len());
    entry.extend_from_slice(hash);
    entry.extend_from_slice(&len.to_le_bytes());
    entry.extend_from_slice(shard);
    file.write_all(&entry)?;
    file.sync_data()?;
    Ok((self.current, offset, len))
  }

  pub(super) fn read(&self, (number, offset, len): PackLocation) -> io::Result<Vec<u8>> {
    let mut file = File::open(self.path(number))?;
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = vec![0u8; len as usize];
    file.read_exact(&mut bytes)?;
    Ok(bytes)
  }

  /// Every entry of a pack whose bytes match its hash, in file order. A torn
  /// entry at the end, left by a crash during an append, ends the scan.
  pub(super) fn scan(&self, number: u32) -> io::Result<Vec<(Hash, PackLocation)>> {
    let mut reader = BufReader::new(File::open(self.path(number))?);
    let mut entries = Vec::new();
    let mut offset = 0u64;
    loop {
      let mut header = [0u8; ENTRY_HEADER as usize];
      if reader.read_exact(&mut header).is_err() {
        break;
      }
      let mut hash = [0u8; 32];
      hash.copy_from_slice(&header[..32]);
      let len = u32::from_le_bytes([header[32], header[33], header[34], header[35]]);
      let mut bytes = vec![0u8; len as usize];
      if reader.read_exact(&mut bytes).is_err() {
        break;
      }
      if blake3::hash(&bytes).as_bytes() == &hash {
        entries.push((hash, (number, offset + ENTRY_HEADER, len)));
      }
      offset += ENTRY_HEADER + u64::from(len);
    }
    Ok(entries)
  }

  /// Size of a pack file.
  pub(super) fn size(&self, number: u32) -> u64 {
    fs::metadata(self.path(number)).map_or(0, |m| m.len())
  }

  pub(super) fn current(&self) -> u32 {
    self.current
  }

  /// Starts a new pack, so compaction never appends to a pack it is rewriting.
  pub(super) fn start_new(&mut self) {
    self.current += 1;
  }
}
