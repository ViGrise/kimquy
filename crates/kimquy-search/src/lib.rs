//! Local search for Kimquy.
//!
//! The client builds a full-text index (Tantivy) from the merged view of the
//! catalogs it subscribes to, metadata-only subscriptions included, and from
//! the contents of text files the node keeps whole when it asks for them.
//! Queries never leave the machine. The index is a cache: it is rebuilt from the
//! catalogs, so losing it loses nothing. See `docs/catalogs.md`, "Search".

mod contents;
mod error;
mod index;
mod pdf;
mod query;
mod schema;

pub use contents::MAX_CONTENTS;
pub use error::SearchError;
pub use index::SearchIndex;
pub use pdf::{PdfReader, write_pdf_text};
pub use query::{Hit, HitKind, Search};

/// Version of the index layout. A new version builds a new index beside the
/// old one, which is a cache and may be deleted.
pub const INDEX_VERSION: u32 = 3;
