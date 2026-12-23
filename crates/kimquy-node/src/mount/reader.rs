//! Reading a mounted file at any position: from its whole copy, or from the
//! groups its stored stream is made of, each fetched when a read needs it.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{Arc, Weak};

use kimquy_catalog::{CatalogId, Record};
use kimquy_content::{Codec, FRAME_SIZE, OriginalReader};
use tokio::runtime::Handle;

use super::cache::GroupCache;
use crate::node::FoundFile;
use crate::{Node, NodeError};

pub(super) fn gone() -> NodeError {
  NodeError::Unavailable("the node is shutting down".into())
}

/// An open file of a catalog, read at any position.
pub(crate) enum FileReader {
  Whole(OriginalReader<File>),
  Groups(Box<Decoded>),
}

/// Blocks of original bytes kept for an open file. Systems read ahead in
/// small pieces and out of order, and a block is decoded as a whole.
const KEPT_BLOCKS: usize = 8;

/// A file read through its stored stream, with the blocks decoded last.
pub(crate) struct Decoded {
  reader: OriginalReader<StoredGroups>,
  blocks: VecDeque<(u64, Vec<u8>)>,
}

impl Decoded {
  fn read_at(&mut self, offset: u64, length: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(length);
    while bytes.len() < length {
      let at = offset + bytes.len() as u64;
      let number = at / FRAME_SIZE as u64;
      let within = (at % FRAME_SIZE as u64) as usize;
      let block = self.block(number)?;
      let rest = block.get(within..).unwrap_or_default();
      if rest.is_empty() {
        break;
      }
      bytes.extend_from_slice(&rest[..rest.len().min(length - bytes.len())]);
    }
    Ok(bytes)
  }

  fn block(&mut self, number: u64) -> io::Result<&[u8]> {
    let kept = self.blocks.iter().position(|(at, _)| *at == number);
    let block = match kept.and_then(|index| self.blocks.remove(index)) {
      Some(block) => block,
      None => {
        self.blocks.truncate(KEPT_BLOCKS - 1);
        let start = number * FRAME_SIZE as u64;
        (number, self.reader.read_at(start, FRAME_SIZE)?)
      }
    };
    self.blocks.push_front(block);
    Ok(self.blocks.front().map_or(&[], |(_, bytes)| bytes))
  }
}

impl FileReader {
  pub(super) fn open(
    node: &Arc<Node>,
    runtime: &Handle,
    catalog: CatalogId,
    record: &Record,
    cache: Arc<GroupCache>,
  ) -> Result<Self, NodeError> {
    let content = record.content_id;
    node.check_blocklist(&content)?;
    let unreadable = |e: kimquy_content::ContentError| NodeError::Unavailable(e.to_string());
    let whole = node
      .store()
      .open_whole_file(content)
      .map_err(|e| NodeError::Unavailable(e.to_string()))?;
    if let Some(whole) = whole {
      return OriginalReader::new(&Codec::None, whole, record.size)
        .map(Self::Whole)
        .map_err(unreadable);
    }
    let found = runtime.block_on(node.locate(catalog, record.clone()))?;
    let (codec, length) = (found.layout.codec().clone(), found.layout.original_len());
    let groups = StoredGroups {
      node: Arc::downgrade(node),
      runtime: runtime.clone(),
      found,
      cache,
      position: 0,
      current: None,
    };
    OriginalReader::new(&codec, groups, length)
      .map(|reader| {
        Self::Groups(Box::new(Decoded {
          reader,
          blocks: VecDeque::new(),
        }))
      })
      .map_err(unreadable)
  }

  /// Reads up to `length` bytes at `offset`; fewer only at the end of the file.
  pub(crate) fn read_at(&mut self, offset: u64, length: usize) -> io::Result<Vec<u8>> {
    match self {
      Self::Whole(reader) => reader.read_at(offset, length),
      Self::Groups(reader) => reader.read_at(offset, length),
    }
  }
}

/// The stored stream of a file, rebuilt group by group from the store, the
/// catalog's holders and the file's sources.
pub(super) struct StoredGroups {
  node: Weak<Node>,
  runtime: Handle,
  found: FoundFile,
  cache: Arc<GroupCache>,
  position: u64,
  /// The group read last.
  current: Option<(usize, Vec<u8>)>,
}

impl StoredGroups {
  fn group(&mut self, group: usize) -> io::Result<&[u8]> {
    if self.current.as_ref().is_none_or(|(at, _)| *at != group) {
      let content = self.found.layout.content_id();
      let node = self
        .node
        .upgrade()
        .ok_or_else(|| io::Error::other(gone()))?;
      node.check_blocklist(&content).map_err(io::Error::other)?;
      let bytes = match self.cache.get(content, group) {
        Some(bytes) => bytes,
        None => {
          let bytes = self
            .runtime
            .block_on(node.stored_group(&self.found, group))
            .map_err(io::Error::other)?;
          // A full disk leaves the mount readable, only slower.
          let _ = self.cache.put(content, group, &bytes);
          bytes
        }
      };
      self.current = Some((group, bytes));
    }
    Ok(self.current.as_ref().map_or(&[], |(_, bytes)| bytes))
  }
}

impl Read for StoredGroups {
  fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
    if buf.is_empty() || self.position >= self.found.layout.stored_len() {
      return Ok(0);
    }
    let size = self.found.layout.shape().group_size();
    let within = (self.position % size) as usize;
    let bytes = self.group((self.position / size) as usize)?;
    let rest = bytes.get(within..).unwrap_or_default();
    let n = rest.len().min(buf.len());
    buf[..n].copy_from_slice(&rest[..n]);
    self.position += n as u64;
    Ok(n)
  }
}

impl Seek for StoredGroups {
  fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
    let position = match to {
      SeekFrom::Start(at) => Some(at),
      SeekFrom::End(by) => self.found.layout.stored_len().checked_add_signed(by),
      SeekFrom::Current(by) => self.position.checked_add_signed(by),
    };
    self.position = position.ok_or(io::ErrorKind::InvalidInput)?;
    Ok(self.position)
  }
}
