//! The Kimquy node.
//!
//! Wires the layers together: watches publish folders, manages the store,
//! syncs catalogs, serves and fetches shards, and runs replication. See
//! `docs/design.md`, sections 2 and 9.

/// Version of this node implementation.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
