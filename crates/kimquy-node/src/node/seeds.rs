//! The seeds this node joins the network through, and which of them answer.

use kimquy_net::bootstrap::{Seed, parse_seed, resolve_seeds};
use kimquy_net::dht::AddressRecord;
use kimquy_net::{AddressMode, Route};
use n0_future::join_all;

use super::Node;
use crate::NodeError;

/// A node that a seed leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedNode {
  /// Its public key.
  pub public_key: [u8; 32],
  /// Its address in the invite, or the relay it is behind.
  pub route: Option<Route>,
  /// Where the IP data places its address.
  pub country: Option<String>,
  /// Whether it answered.
  pub answered: bool,
}

/// A seed with the nodes it leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedStatus {
  /// The invite or DNS name.
  pub seed: String,
  /// Whether it is built into the program, and not from `network.seeds`.
  pub built_in: bool,
  /// The nodes: one for an invite, and those a name lists. None for a name
  /// that did not resolve, or that a relay-only node does not look up.
  pub nodes: Vec<SeedNode>,
}

impl Node {
  /// Asks every seed whether it is there.
  pub async fn seeds(&self) -> Result<Vec<SeedStatus>, NodeError> {
    let config = self.config();
    let own = config.own_seeds()?;
    let lookup = config.net_config([0; 32])?.address == AddressMode::Public;
    let checks = config.seed_invites()?.into_iter().map(|text| {
      let built_in = !own.contains(&text);
      async move {
        let seed: Seed = parse_seed(&text)?;
        let records = resolve_seeds(&[seed], lookup).await;
        let nodes = records.iter().map(|record| self.seed_node(record));
        Ok(SeedStatus {
          seed: text,
          built_in,
          nodes: join_all(nodes).await,
        })
      }
    });
    join_all(checks).await.into_iter().collect()
  }

  async fn seed_node(&self, record: &AddressRecord) -> SeedNode {
    let answered = match record.endpoint_addr() {
      // The invite of this node itself.
      _ if record.public_key == self.network.public_key() => true,
      Ok(addr) => self.network.dht().ping(&addr).await,
      Err(_) => false,
    };
    let address = record.addrs.first().map(|address| address.ip());
    let route = match (address, &record.relay) {
      (Some(address), _) => Some(Route::Direct(address)),
      (None, Some(relay)) => Some(Route::Relay(relay.clone())),
      (None, None) => None,
    };
    SeedNode {
      public_key: record.public_key,
      country: address.and_then(|address| self.ip_data().1.locate(address).country),
      route,
      answered,
    }
  }
}
