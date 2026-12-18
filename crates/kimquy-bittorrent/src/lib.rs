//! BitTorrent source for Kimquy.
//!
//! Implements the external source contract of `kimquy-sources` for `btih`
//! identifiers, and seeds what the node holds.
//!
//! Creates single-file torrents for published files, seeds the content a
//! node holds (whole files, and data shards that line up with pieces), and
//! fetches missing pieces from swarms for readers and for self-healing. It
//! handles only infohashes listed in subscribed catalogs. Relay-fronted nodes
//! never use it. See `docs/design.md`, section 6.
