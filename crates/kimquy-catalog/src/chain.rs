//! Verifying who owns a catalog, and which header and branch roots count.

use std::collections::BTreeMap;

use crate::{BranchRoot, CatalogError, CatalogId, Genesis, Header, KeyId, Reset};

/// What a node has collected about one catalog: the genesis, headers and
/// recovery resets. Entries from several peers
/// may be put together; [`HeaderChain::verify`] keeps the ones that count.
#[derive(Debug, Clone)]
pub struct HeaderChain {
  /// The catalog's genesis.
  pub genesis: Genesis,
  /// Signed headers.
  pub headers: Vec<Header>,
  /// Signed recovery resets.
  pub resets: Vec<Reset>,
}

/// A catalog whose owner chain verified.
#[derive(Debug, Clone)]
pub struct VerifiedCatalog {
  /// The catalog.
  pub id: CatalogId,
  /// The current header.
  pub header: Header,
  /// The current owner key.
  pub owner: KeyId,
  /// Number of recovery resets applied.
  pub epoch: u64,
  /// The current recovery key.
  pub recovery: KeyId,
  /// The resets that apply, in epoch order.
  pub resets: Vec<Reset>,
}

impl HeaderChain {
  /// Finds the current owner and header.
  ///
  /// Ownership starts with the genesis owner key. Resets apply in epoch
  /// order, each signed by the recovery key the previous epoch named, and
  /// hand the catalog to a new owner from header version `seq + 1` on. An
  /// owner key names no successor: whoever keeps a copy of a retired one could
  /// name another at any time. The current header is the highest version that
  /// the current owner signed. Ties between versions go to the encoding with
  /// the higher hash, so every node picks the same header.
  pub fn verify(&self) -> Result<VerifiedCatalog, CatalogError> {
    let id = self.genesis.id()?;
    let mut owner = self.genesis.owner;
    let mut recovery = self.genesis.recovery;
    let mut from_seq = 0;
    let mut epoch = 0;
    let mut last_reset_seq = None;
    let mut applied_resets = Vec::new();

    loop {
      let next = epoch + 1;
      let reset = ranked(
        self.resets.iter().filter(|r| {
          r.catalog == id
            && r.epoch == next
            && r.recovery.id() == recovery
            && last_reset_seq.is_none_or(|seq| r.seq >= seq)
            && r.verify_signature().is_ok()
        }),
        |r| (r.time, encoding_hash(r.encode())),
      );
      let Some(reset) = reset else { break };
      owner = reset.owner;
      recovery = reset.next_recovery;
      from_seq = reset.seq.saturating_add(1);
      last_reset_seq = Some(reset.seq);
      epoch = next;
      applied_resets.push(reset.clone());
    }

    let current = ranked(
      self.headers.iter().filter(|h| {
        h.catalog == id
          && h.owner.id() == owner
          && h.seq >= from_seq
          && h.verify_signature().is_ok()
      }),
      |h| (h.seq, encoding_hash(h.encode())),
    )
    .ok_or_else(|| CatalogError::Chain("no header signed by the current owner key".into()))?;

    Ok(VerifiedCatalog {
      id,
      header: current.clone(),
      owner,
      epoch,
      recovery,
      resets: applied_resets,
    })
  }
}

impl VerifiedCatalog {
  /// Keeps, for each signer the header allows, the valid branch root with
  /// the highest version.
  pub fn current_branches<'a>(
    &self,
    roots: impl IntoIterator<Item = &'a BranchRoot>,
  ) -> Vec<BranchRoot> {
    let mut best: BTreeMap<KeyId, Vec<&BranchRoot>> = BTreeMap::new();
    for root in roots {
      if root.catalog == self.id
        && self.header.allows_branch(root).unwrap_or(false)
        && root.verify_signature().is_ok()
      {
        best.entry(root.signer.id()).or_default().push(root);
      }
    }
    best
      .into_values()
      .filter_map(|roots| {
        ranked(roots.into_iter(), |r| (r.seq, encoding_hash(r.encode()))).cloned()
      })
      .collect()
  }
}

/// The item with the highest rank.
fn ranked<'a, T, R: Ord>(
  items: impl Iterator<Item = &'a T>,
  rank: impl Fn(&T) -> R,
) -> Option<&'a T> {
  items
    .map(|item| (rank(item), item))
    .max_by(|a, b| a.0.cmp(&b.0))
    .map(|(_, item)| item)
}

/// Hash of an encoding, which breaks ties between two versions with the same number.
fn encoding_hash(encoded: Result<Vec<u8>, CatalogError>) -> Option<[u8; 32]> {
  encoded.ok().map(|bytes| *blake3::hash(&bytes).as_bytes())
}
