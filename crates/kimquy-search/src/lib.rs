//! Local search for Kimquy.
//!
//! The client builds a full-text index (Tantivy) from the merged view of the
//! catalogs it subscribes to, metadata-only subscriptions included, and
//! optionally from the text of files it holds whole. Queries never leave the
//! machine. See `docs/design.md`, section 7.
