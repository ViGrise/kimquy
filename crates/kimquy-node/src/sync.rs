//! Publishing catalogs to the network and syncing them from it.

use kimquy_catalog::tree::{self, MemoryNodes, NodeHash, NodeSource, NodeStore};
use kimquy_catalog::{BranchRoot, CatalogHead, CatalogId};
use kimquy_net::{Network, Peer};

use crate::locate::Location;
use crate::{Catalogs, NodeError};

/// How long a holder may take to connect or answer during a sync.
const PEER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// What a sync found and fetched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncReport {
  /// Version of the current header.
  pub header_seq: u64,
  /// The current branch roots, whose trees the node now holds.
  pub branches: Vec<BranchRoot>,
  /// Tree nodes fetched from peers.
  pub nodes_fetched: usize,
  /// Holders the DHT listed.
  pub holders: usize,
}

/// Publishes the node's head of `catalog` to the DHT and announces the node
/// as a holder with `capacity` bytes at `location`. The trees must already be in
/// [`Catalogs::nodes`], as [`kimquy_catalog::Branch::commit`] writes them.
pub async fn publish_catalog(
  network: &Network,
  catalogs: &Catalogs,
  catalog: CatalogId,
  capacity: u64,
  location: &Location,
) -> Result<(), NodeError> {
  let head = catalogs
    .head(&catalog)?
    .ok_or_else(|| NodeError::Unavailable(format!("no head kept for catalog {catalog}")))?;
  network
    .dht()
    .publish_head(catalog.0, head.encode()?)
    .await?;
  network
    .dht()
    .announce_holder(
      catalog.0,
      capacity,
      location.country.clone(),
      location.network.clone(),
    )
    .await?;
  Ok(())
}

/// Brings the node's copy of `catalog` up to date: merges the heads from the
/// DHT and from the catalog's holders, then fetches the tree nodes of the
/// current branch versions that the node lacks. Every head is verified
/// before it is kept, and every tree is checked whole before any of its
/// nodes is kept.
pub async fn sync_catalog(
  network: &Network,
  catalogs: &Catalogs,
  catalog: CatalogId,
) -> Result<SyncReport, NodeError> {
  if let Some(bytes) = network.dht().head(catalog.0).await? {
    merge(catalogs, &bytes);
  }
  let holders = network.dht().holders(catalog.0).await;
  let others = holders
    .iter()
    .filter(|h| h.public_key != network.public_key())
    .filter_map(|h| iroh::PublicKey::from_bytes(&h.public_key).ok());
  // Holders are asked at once, so unreachable ones cost one timeout in all.
  let answers = n0_future::join_all(others.map(|key| async move {
    let peer = tokio::time::timeout(PEER_TIMEOUT, network.connect(key))
      .await
      .ok()?
      .ok()?;
    let head = tokio::time::timeout(PEER_TIMEOUT, peer.head(&catalog.0)).await;
    Some((peer, head.ok().and_then(Result::ok).flatten()))
  }))
  .await;
  let mut peers = Vec::new();
  for (peer, head) in answers.into_iter().flatten() {
    if let Some(bytes) = head {
      merge(catalogs, &bytes);
    }
    peers.push(peer);
  }

  let head = catalogs
    .head(&catalog)?
    .ok_or_else(|| NodeError::Unavailable(format!("no peer knows catalog {catalog}")))?;
  let (verified, branches) = head.verify()?;
  let mut nodes_fetched = 0;
  for root in &branches {
    for tree_root in [root.records, root.tombstones] {
      nodes_fetched += fetch_tree(catalogs, &peers, tree_root).await?;
    }
  }
  Ok(SyncReport {
    header_seq: verified.header.seq,
    branches,
    nodes_fetched,
    holders: holders.len(),
  })
}

/// Keeps a head received from a peer when it verifies; anything else is ignored.
fn merge(catalogs: &Catalogs, bytes: &[u8]) {
  if let Ok(head) = CatalogHead::decode(bytes) {
    let _ = catalogs.merge_head(&head);
  }
}

/// Fetches the nodes of the tree at `root` that the node lacks, then checks
/// the whole tree and keeps them.
async fn fetch_tree(
  catalogs: &Catalogs,
  peers: &[Peer],
  root: NodeHash,
) -> Result<usize, NodeError> {
  let mut local = catalogs.nodes();
  let mut staged = MemoryNodes::new();
  let mut pending = vec![root];
  while let Some(hash) = pending.pop() {
    if local.has_node(&hash)? || staged.has_node(&hash)? {
      continue;
    }
    let bytes = fetch_object(peers, &hash).await?;
    pending.extend(tree::children(&hash, &bytes)?);
    staged.put_node(hash, bytes)?;
  }
  let source = Layered {
    staged: &staged,
    local: &local.clone(),
  };
  Ok(tree::fetch(&root, &mut local, &source)?)
}

/// Asks each peer in turn for the object with `hash`; the network layer
/// checks the bytes against the hash.
async fn fetch_object(peers: &[Peer], hash: &NodeHash) -> Result<Vec<u8>, NodeError> {
  for peer in peers {
    if let Ok(Ok(Some(bytes))) = tokio::time::timeout(PEER_TIMEOUT, peer.object(&hash.0)).await {
      return Ok(bytes);
    }
  }
  Err(NodeError::Unavailable(format!(
    "no holder has tree node {hash}"
  )))
}

/// Staged nodes first, then the node's own, so [`tree::fetch`] can check
/// trees that share subtrees with versions the node already holds.
struct Layered<'a, A, B> {
  staged: &'a A,
  local: &'a B,
}

impl<A: NodeSource, B: NodeSource> NodeSource for Layered<'_, A, B> {
  fn node(&self, hash: &NodeHash) -> Result<Option<Vec<u8>>, kimquy_catalog::CatalogError> {
    match self.staged.node(hash)? {
      Some(bytes) => Ok(Some(bytes)),
      None => self.local.node(hash),
    }
  }
}
