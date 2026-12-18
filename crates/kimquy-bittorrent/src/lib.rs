//! BitTorrent source for Kimquy.
//!
//! Implements the external source contract of `kimquy-sources` for `btih`
//! identifiers with `librqbit`: an infohash in hexadecimal, followed by
//! `/` and the file's path inside the torrent when the torrent holds more
//! than one file. The client starts on first use, finds peers through the
//! Mainline DHT and the torrent's trackers, downloads only the pieces of
//! the requested range, and removes the torrent when the range is read, so
//! a node never seeds what it did not choose. Every piece is checked
//! against the torrent's SHA-1 hashes, and shared verification checks the
//! bytes again against the layout record. Relay-fronted nodes never use it.
//! See `docs/design.md`, section 6.

mod identifier;
mod source;

pub use source::{BitTorrentOptions, BitTorrentSource};
