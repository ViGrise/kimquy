//! The torrent of a published file: a BitTorrent v1 single-file torrent
//! with 1 MiB pieces whose name is the file's ContentID in hexadecimal, so
//! anyone with the file computes the same infohash.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use sha1::{Digest, Sha1};

/// Bytes per piece.
pub const PIECE_LEN: usize = 1 << 20;

/// A torrent file and its infohash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Torrent {
  /// SHA-1 of the bencoded info dictionary.
  pub infohash: [u8; 20],
  /// The `.torrent` file: a dictionary holding only `info`.
  pub bytes: Vec<u8>,
}

impl Torrent {
  /// A torrent from its `.torrent` file, as [`torrent_of_file`] writes it.
  pub fn from_bytes(bytes: Vec<u8>) -> Option<Self> {
    let info = bytes.strip_prefix(b"d4:info")?.strip_suffix(b"e")?;
    Some(Self {
      infohash: Sha1::digest(info).into(),
      bytes,
    })
  }

  /// The infohash in lowercase hexadecimal, as `btih` identifiers write it.
  pub fn btih(&self) -> String {
    self.infohash.iter().map(|b| format!("{b:02x}")).collect()
  }
}

/// The torrent of the file at `path`, named `name`.
pub fn torrent_of_file(path: &Path, name: &str) -> io::Result<Torrent> {
  let mut file = File::open(path)?;
  let mut pieces = Vec::new();
  let mut length: u64 = 0;
  let mut piece = vec![0; PIECE_LEN];
  loop {
    let filled = fill(&mut file, &mut piece)?;
    if filled == 0 {
      break;
    }
    length += filled as u64;
    pieces.extend_from_slice(&Sha1::digest(&piece[..filled]));
    if filled < PIECE_LEN {
      break;
    }
  }
  // Keys of a bencoded dictionary are sorted by their bytes.
  let mut info = Vec::new();
  info.push(b'd');
  bytes(&mut info, b"length");
  integer(&mut info, length);
  bytes(&mut info, b"name");
  bytes(&mut info, name.as_bytes());
  bytes(&mut info, b"piece length");
  integer(&mut info, PIECE_LEN as u64);
  bytes(&mut info, b"pieces");
  bytes(&mut info, &pieces);
  info.push(b'e');
  let infohash = Sha1::digest(&info).into();
  let mut torrent = Vec::with_capacity(info.len() + 8);
  torrent.push(b'd');
  bytes(&mut torrent, b"info");
  torrent.extend_from_slice(&info);
  torrent.push(b'e');
  Ok(Torrent {
    infohash,
    bytes: torrent,
  })
}

/// Reads until `buf` is full or the file ends; returns the bytes read.
fn fill(file: &mut File, buf: &mut [u8]) -> io::Result<usize> {
  let mut filled = 0;
  while filled < buf.len() {
    match file.read(&mut buf[filled..])? {
      0 => break,
      n => filled += n,
    }
  }
  Ok(filled)
}

fn bytes(out: &mut Vec<u8>, value: &[u8]) {
  out.extend_from_slice(value.len().to_string().as_bytes());
  out.push(b':');
  out.extend_from_slice(value);
}

fn integer(out: &mut Vec<u8>, value: u64) {
  out.push(b'i');
  out.extend_from_slice(value.to_string().as_bytes());
  out.push(b'e');
}
