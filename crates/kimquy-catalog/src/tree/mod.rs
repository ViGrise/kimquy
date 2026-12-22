//! Merkle search trees keyed by ContentID.
//!
//! Each key has a level: the number of leading zero 4-bit digits of its
//! level hash, so about one key in 16 rises a level. A node holds the keys of
//! one level in order, and between them points to the subtree of the keys
//! that fall in that gap, whose root is at the highest level among them.
//! The shape therefore depends only on the keys, so two nodes with the same
//! entries have the same root hash whatever order they were added in.
//!
//! Nodes are deterministic CBOR addressed by their BLAKE3 hash. Every read
//! checks the hash, key order, key levels and key ranges, so a node source
//! cannot pass off a malformed tree or a false proof.

mod build;
mod node;
mod query;
mod store;
mod sync;
#[cfg(test)]
mod tests;
mod update;

use kimquy_content::HASH_LEN;

pub use build::build;
pub use node::{NodeHash, children, key_level};
pub use query::{for_each, get, get_with_proof, verify_proof};
pub use store::{FolderNodes, MemoryNodes, NodeSource, NodeStore};
pub use sync::fetch;
pub use update::{Changes, update};

/// A tree key: a ContentID.
pub type Key = [u8; HASH_LEN];

/// The encoded nodes on the path from a root to a key.
pub type Proof = Vec<Vec<u8>>;
