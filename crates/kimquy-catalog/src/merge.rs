//! The merged view subscribers see: one catalog from every valid branch.

use std::collections::BTreeMap;

use crate::tree::Key;
use crate::{Branch, Entry, KeyId, Record};

/// An entry in the merged view and the signer whose version won.
#[derive(Debug, Clone, PartialEq)]
pub struct Visible<E: Entry = Record> {
  /// The winning entry.
  pub entry: E,
  /// The signer of the branch that holds it.
  pub signer: KeyId,
}

/// What a catalog lists: files, catalogs or blocked ContentIDs, by key.
///
/// When several branches hold an entry for one key, the later `time` wins,
/// with the higher signer key on a tie, so every node picks the same entry.
/// A tombstone in any branch removes the key, because removal must not depend
/// on which machine published the entry, unless the winning entry is newer
/// than every tombstone for it: that entry restores one removed by mistake.
#[derive(Debug, Clone, PartialEq)]
pub struct MergedView<E: Entry = Record>(BTreeMap<Key, Visible<E>>);

impl<E: Entry> Default for MergedView<E> {
  fn default() -> Self {
    Self(BTreeMap::new())
  }
}

impl<E: Entry> MergedView<E> {
  /// Merges the current branches of a catalog.
  pub fn new<'a>(branches: impl IntoIterator<Item = (KeyId, &'a Branch<E>)>) -> Self
  where
    E: 'a,
  {
    let mut winners: BTreeMap<Key, Visible<E>> = BTreeMap::new();
    let mut removed: BTreeMap<Key, u64> = BTreeMap::new();
    for (signer, branch) in branches {
      for (key, entry) in branch.entries() {
        let wins = winners
          .get(key)
          .is_none_or(|current| (entry.time(), signer) > (current.entry.time(), current.signer));
        if wins {
          winners.insert(
            *key,
            Visible {
              entry: entry.clone(),
              signer,
            },
          );
        }
      }
      for (key, tombstone) in branch.tombstones() {
        let time = removed.entry(*key).or_default();
        *time = (*time).max(tombstone.time);
      }
    }
    winners.retain(|key, visible| {
      removed
        .get(key)
        .is_none_or(|time| visible.entry.time() > *time)
    });
    Self(winners)
  }

  /// The entry with `key`, if the catalog lists it.
  pub fn get(&self, key: &Key) -> Option<&Visible<E>> {
    self.0.get(key)
  }

  /// Drops the entries whose key `keep` does not accept.
  pub fn retain(&mut self, keep: impl Fn(&Key) -> bool) {
    self.0.retain(|key, _| keep(key));
  }

  /// Every listed entry, by key.
  pub fn iter(&self) -> impl Iterator<Item = (&Key, &Visible<E>)> {
    self.0.iter()
  }

  /// Number of listed entries.
  pub fn len(&self) -> usize {
    self.0.len()
  }

  /// Whether the catalog lists nothing.
  pub fn is_empty(&self) -> bool {
    self.0.is_empty()
  }
}
