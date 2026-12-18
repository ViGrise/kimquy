//! Replication for Kimquy.
//!
//! Nodes subscribe to catalogs and hold the shards that weighted rendezvous
//! placement assigns them within a quota and per-country limits, audit peers
//! with sampled chunk challenges proven against the layout record, and
//! rebuild shards when a group drops below the healing threshold. See `docs/design.md`, section 5.

pub mod audit;
pub mod healing;
pub mod placement;
pub mod standing;
