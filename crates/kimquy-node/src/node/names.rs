//! What nodes call themselves (`network.name`): the name this node tells, and
//! those of the nodes it meets. A name decides nothing here; it is shown to
//! the operator beside the key. The node asks for names while someone looks
//! at them, and keeps them in memory.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kimquy_net::profile::Profile;

use super::file_transfers::PeerId;
use super::{Node, now};
use crate::{NodeConfig, NodeError, lock};

/// The encoded profile the node serves; `None` without a name.
pub(crate) type SharedProfile = Arc<Mutex<Option<Vec<u8>>>>;

/// Most nodes whose names are kept.
const MOST_NAMES: usize = 2000;
/// Nodes asked in one round.
const ASKED: usize = 64;
/// How long a node may take to answer.
const TIMEOUT: Duration = Duration::from_secs(5);
/// Seconds after which a node is asked again, when it gave a name and when
/// it did not.
const NAMED_FOR: u64 = 6 * 60 * 60;
const NAMELESS_FOR: u64 = 60 * 60;

/// What each node said, and when it was asked.
type Said = HashMap<[u8; 32], (Option<String>, u64)>;

/// The names of the nodes this node knows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NodeNames {
  /// The names given, by public key.
  pub names: Vec<([u8; 32], String)>,
  /// Whether more nodes are still to be asked.
  pub more: bool,
}

/// The profile that `config` has the node serve.
pub(super) fn profile_of(config: &NodeConfig) -> Result<Option<Vec<u8>>, NodeError> {
  let profile = config.node_name()?.map(|name| Profile { name }.encode());
  Ok(profile.transpose()?)
}

impl Node {
  /// The names of the nodes this node knows, holds catalogs with or
  /// transfers files with. Asks the next of those it does not know the
  /// names of, for a few seconds.
  pub async fn names(&self) -> Result<NodeNames, NodeError> {
    let contacts = self.network.dht().snapshot();
    let holders: Vec<[u8; 32]> = lock(&self.rated).values().flatten().copied().collect();
    let peers = self.transfer_peers().into_keys();
    let peers = peers.filter_map(|peer| match peer {
      PeerId::Node(key) => Some(key),
      PeerId::Address(_) => None,
    });
    let me = self.network.public_key();
    let mut seen = HashSet::new();
    let known: Vec<[u8; 32]> = peers
      .chain(holders)
      .chain(contacts.into_iter().map(|record| record.public_key))
      .filter(|key| *key != me && seen.insert(*key))
      .take(MOST_NAMES)
      .collect();

    let now = now();
    let mut due: Vec<[u8; 32]> = {
      let mut said = lock(&self.names);
      said.retain(|key, _| seen.contains(key));
      let is_due = |key: &&[u8; 32]| {
        said.get(*key).is_none_or(|(name, at)| {
          let kept = if name.is_some() {
            NAMED_FOR
          } else {
            NAMELESS_FOR
          };
          now.saturating_sub(*at) >= kept
        })
      };
      known.iter().filter(is_due).copied().collect()
    };
    let more = due.len() > ASKED;
    due.truncate(ASKED);
    let asked = due.into_iter().map(|key| async move {
      // A relay-only node calls peers through its own relays alone.
      let name = if self.may_call(&key).await {
        let answer = tokio::time::timeout(TIMEOUT, self.network.profile_of(&key)).await;
        answer.ok().and_then(Result::ok).flatten()
      } else {
        None
      };
      (key, name.map(|profile| profile.name))
    });
    let answers = n0_future::join_all(asked).await;
    let mut said = lock(&self.names);
    for (key, name) in answers {
      // One that does not answer keeps the name it gave before.
      let before = said.remove(&key).and_then(|(name, _)| name);
      said.insert(key, (name.or(before), now));
    }
    let names = known.iter().filter_map(|key| {
      let (name, _) = said.get(key)?;
      Some((*key, name.clone()?))
    });
    Ok(NodeNames {
      names: names.collect(),
      more,
    })
  }
}

pub(super) type NameBook = Mutex<Said>;
