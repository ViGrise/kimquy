//! Iroh address lookup through the DHT, so a node connects to a peer by its
//! public key alone.

use std::sync::Weak;

use iroh::EndpointId;
use iroh::address_lookup::{AddressLookup, EndpointData, EndpointInfo, Error, Item};
use n0_future::boxed::BoxStream;
use n0_future::stream;

use super::{Dht, Inner};
use crate::NetError;

const PROVENANCE: &str = "kimquy-dht";

/// Resolves endpoint IDs from address records in the DHT, and publishes the
/// node's own record when its addresses change. It holds the DHT weakly,
/// since the DHT holds the endpoint that holds this lookup.
#[derive(Debug, Clone)]
pub(crate) struct DhtLookup(Weak<Inner>);

impl std::fmt::Debug for Inner {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("Inner")
      .field("own", &self.own)
      .finish_non_exhaustive()
  }
}

impl DhtLookup {
  pub(crate) fn new(dht: &Dht) -> Self {
    Self(dht.downgrade())
  }
}

impl AddressLookup for DhtLookup {
  fn publish(&self, _data: &EndpointData) {
    if let Some(dht) = Dht::upgrade(&self.0) {
      // The record is signed from the endpoint's current addresses.
      tokio::spawn(async move {
        let _ = dht.publish_address().await;
      });
    }
  }

  fn resolve(&self, endpoint_id: EndpointId) -> Option<BoxStream<Result<Item, Error>>> {
    let dht = Dht::upgrade(&self.0)?;
    Some(Box::pin(stream::once_future(async move {
      match dht.resolve(endpoint_id.as_bytes()).await {
        Some(addr) => Ok(Item::new(EndpointInfo::from(addr), PROVENANCE, None)),
        None => Err(Error::from_err(
          PROVENANCE,
          NetError::Connect("no address record in the DHT".into()),
        )),
      }
    })))
  }
}
