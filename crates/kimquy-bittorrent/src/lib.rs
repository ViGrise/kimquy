//! BitTorrent for Kimquy: a client that reads `btih` sources and seeds the
//! files and pieces a node keeps, and the torrent a publisher creates for
//! each file.
//!
//! Reading implements the external source contract of `kimquy-sources`:
//! the client finds peers through the Mainline DHT and the torrent's
//! trackers, downloads only the pieces of the requested range, and removes
//! the torrent when the range is read. Every piece is checked against the
//! torrent's SHA-1 hashes, and shared verification checks the bytes again
//! against the layout record. Seeding serves only torrents the node names,
//! read from what it keeps. Relay-fronted nodes use neither. See
//! `docs/sources.md`.

mod client;
mod identifier;
mod seed;
mod source;
mod torrent;

pub use client::{BitTorrentClient, BitTorrentOptions};
pub use identifier::infohash_of;
pub use seed::{PieceReader, Share, Swarm, SwarmPeer};
pub use source::BitTorrentSource;
pub use torrent::{Torrent, torrent_of_file};
