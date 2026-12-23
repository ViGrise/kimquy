//! What this node remembers of other holders across restarts, the ratings
//! it signs for others (`reputation.share`), and those it takes from nodes
//! its operator trusts (`reputation.trusted`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kimquy_content::replace_file;
use kimquy_net::ratings::Ratings;
use kimquy_replicate::standing::Standing;

use super::{Node, now};
use crate::{NodeError, lock};

/// File in the store folder that keeps the standing of other holders.
const STANDING_FILE: &str = "standing";
/// Folder in the store folder for the ratings of trusted nodes.
const RATINGS_FOLDER: &str = "ratings";
/// Seconds after which a trusted node is asked for newer ratings.
const REFRESH: u64 = 24 * 60 * 60;
/// How long a trusted node may take to answer.
const TIMEOUT: Duration = Duration::from_secs(10);

/// The encoded ratings the node serves; `None` while it shares none.
pub(crate) type SharedRatings = Arc<Mutex<Option<Vec<u8>>>>;

/// Reads the standing kept in `folder`. A missing or damaged file is an
/// empty one: standing is earned again through audits.
pub(super) fn load_standing(folder: &Path) -> Standing {
  fs::read(folder.join(STANDING_FILE))
    .ok()
    .and_then(|bytes| Standing::decode(&bytes, now()))
    .unwrap_or_default()
}

/// The ratings of trusted nodes, by signer.
pub(super) struct TrustedRatings {
  folder: PathBuf,
  kept: Mutex<HashMap<[u8; 32], Ratings>>,
}

impl TrustedRatings {
  /// The ratings of `trusted` kept in the store folder.
  pub(super) fn load(store_folder: &Path, trusted: &[[u8; 32]]) -> Self {
    let ratings = Self {
      folder: store_folder.join(RATINGS_FOLDER),
      kept: Mutex::default(),
    };
    ratings.trust(trusted);
    ratings
  }

  /// Counts the ratings of `trusted` alone from now on: those kept in the
  /// store folder at once, the others once they are fetched.
  pub(super) fn trust(&self, trusted: &[[u8; 32]]) {
    let mut kept = lock(&self.kept);
    kept.retain(|signer, _| trusted.contains(signer));
    for signer in trusted {
      if kept.contains_key(signer) {
        continue;
      }
      let read = fs::read(self.folder.join(name(signer)))
        .ok()
        .and_then(|bytes| Ratings::decode(&bytes).ok())
        .filter(|ratings| ratings.signer == *signer);
      if let Some(ratings) = read {
        kept.insert(*signer, ratings);
      }
    }
  }

  fn keep(&self, ratings: Ratings) -> Result<(), NodeError> {
    replace_file(&self.folder.join(name(&ratings.signer)), &ratings.encode()?)?;
    lock(&self.kept).insert(ratings.signer, ratings);
    Ok(())
  }

  /// The earliest time since which a trusted node says `holder` passes.
  pub(super) fn since(&self, holder: &[u8; 32]) -> Option<u64> {
    let now = now();
    lock(&self.kept)
      .values()
      .filter(|ratings| ratings.is_current(now))
      .filter_map(|ratings| ratings.since(holder))
      .min()
  }
}

impl Node {
  /// Saves the standing of other holders, signs the node's ratings when it
  /// shares them, and asks trusted nodes for theirs once a day. A trusted
  /// node that does not answer is asked again in the next round.
  pub(super) async fn exchange_ratings(&self) -> Result<(), NodeError> {
    let now = now();
    let (standing, proven) = {
      let mut standing = lock(&self.standing);
      (standing.encode(now), standing.all_proven())
    };
    replace_file(&self.folder.join(STANDING_FILE), &standing)?;
    if self.config().shares_ratings()? {
      // A node announces the catalogs it gives space to. Naming holders of
      // others would tell which catalogs it only reads.
      let mut given = HashSet::new();
      for catalog in self.held()? {
        if self.space(catalog)? > 0 {
          given.insert(catalog);
        }
      }
      let announced: HashSet<[u8; 32]> = {
        let mut rated = lock(&self.rated);
        rated.retain(|catalog, _| given.contains(catalog));
        rated.values().flatten().copied().collect()
      };
      let named: BTreeMap<[u8; 32], u64> = proven
        .into_iter()
        .filter(|(holder, _)| announced.contains(holder))
        .collect();
      let signed = if named.is_empty() {
        None
      } else {
        Some(self.network.sign_ratings(named, now)?.encode()?)
      };
      *lock(&self.shared_ratings) = signed;
    } else {
      *lock(&self.shared_ratings) = None;
    }
    let due: Vec<[u8; 32]> = {
      let kept = lock(&self.trusted.kept);
      let fresh = |ratings: &Ratings| ratings.time + REFRESH > now;
      let trusted = self.config().trusted_nodes()?.into_iter();
      trusted
        .filter(|signer| !kept.get(signer).is_some_and(fresh))
        .collect()
    };
    let asked = due.into_iter().map(|signer| async move {
      tokio::time::timeout(TIMEOUT, self.network.ratings_of(&signer))
        .await
        .ok()?
        .ok()?
    });
    for ratings in n0_future::join_all(asked).await.into_iter().flatten() {
      if ratings.is_current(now) {
        self.trusted.keep(ratings)?;
      }
    }
    Ok(())
  }

  /// Since when `holder` has passed audits, for how established it is: this
  /// node's own audits must count it now, and the word of a trusted node
  /// can only make the span longer.
  pub(super) fn established_since(&self, holder: &[u8; 32]) -> Option<u64> {
    let own = lock(&self.standing).proven_since(holder)?;
    Some(self.trusted.since(holder).map_or(own, |said| said.min(own)))
  }
}

fn name(key: &[u8; 32]) -> String {
  key.iter().map(|byte| format!("{byte:02x}")).collect()
}
