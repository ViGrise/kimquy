//! Incoming DHT requests: the protocol handler and the checks on stored values.

use std::sync::Arc;

use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::protocol::{AcceptError, ProtocolHandler};

use super::message::{MAX_HEAD, MAX_REQUEST};
use super::store::Origin;
use super::table::ip_range;
use super::{
  AddressRecord, Dht, DhtRequest, DhtResponse, HolderRecord, K, NodeId, Query, ValueKind, lock, now,
};
use crate::bans::{Guard, Visitor};
use crate::{NetError, Route, stream_error};

/// Merges of one head that may cross before a sender has to come again.
const MERGE_TRIES: usize = 5;

impl Dht {
  /// Answers one request from the peer with `peer_key`, whose packets come
  /// by `route`.
  pub(super) async fn answer(
    &self,
    peer_key: [u8; 32],
    route: Option<Route>,
    request: DhtRequest,
  ) -> DhtResponse {
    let origin = match &route {
      _ if self.inner.local_addresses => Origin::Trusted,
      Some(Route::Direct(ip)) => Origin::Range(ip_range(*ip)),
      Some(Route::Relay(url)) => Origin::Relay(url.clone()),
      None => Origin::Relay(String::new()),
    };
    let seen_at = match route {
      Some(Route::Direct(ip)) => Some(ip),
      _ => None,
    };
    // Only a record that belongs to the connected peer enters the table.
    if let Some(from) = request.from.filter(|r| r.public_key == peer_key) {
      lock(&self.inner.unreachable).remove(&from.node_id());
      lock(&self.inner.table).insert(from, seen_at);
    }
    let mut response = DhtResponse {
      from: self.own_record(),
      ..DhtResponse::default()
    };
    match request.query {
      Query::Ping => {}
      Query::FindNode(target) => response.nodes = lock(&self.inner.table).closest(&target, K),
      Query::FindValue(kind, key) => {
        response.values = lock(&self.inner.store).values(kind, &key);
        response.nodes = lock(&self.inner.table).closest(&NodeId(key), K);
      }
      Query::Store(kind, key, value) => {
        response.stored = self.store_local(peer_key, kind, key, value, origin).await;
      }
    }
    response
  }

  /// Keeps a value that the node with the key `sender` sent, after checking
  /// it: a record must be signed by its sender, since each node publishes its
  /// own, and filed under its own key; heads go through the provider.
  pub(super) async fn store_local(
    &self,
    sender: [u8; 32],
    kind: ValueKind,
    key: [u8; 32],
    value: Vec<u8>,
    origin: Origin,
  ) -> bool {
    let now = now();
    match kind {
      ValueKind::Address => match AddressRecord::decode(&value) {
        Ok(record) if record.node_id().0 == key && record.public_key == sender => {
          lock(&self.inner.store).put_address(key, &record, value, origin, now)
        }
        _ => false,
      },
      ValueKind::Holder => match HolderRecord::decode(&value) {
        Ok(record) if record.catalog == key && record.public_key == sender => {
          lock(&self.inner.store).put_holder(&record, value, origin, now)
        }
        _ => false,
      },
      ValueKind::Head => {
        if value.len() > MAX_HEAD {
          return false;
        }
        let head = || lock(&self.inner.store).head(&key).map(<[u8]>::to_vec);
        // Another head may be merged at the same time, and neither may undo
        // the other, so a merge counts only while what it began from is there.
        for _ in 0..MERGE_TRIES {
          let existing = head();
          let provider = Arc::clone(&self.inner.provider);
          let (before, value) = (existing.clone(), value.clone());
          let merged = tokio::task::spawn_blocking(move || {
            provider.merge_head(&key, before.as_deref(), &value)
          })
          .await;
          let Ok(Ok(Some(kept))) = merged else {
            return false;
          };
          let mut store = lock(&self.inner.store);
          if store.head(&key) == existing.as_deref() {
            return store.put_head(key, kept, origin, now);
          }
        }
        false
      }
    }
  }
}

/// Serves DHT requests on [`DHT_ALPN`].
#[derive(Clone)]
pub(crate) struct DhtHandler {
  pub(crate) guard: Guard,
  pub(crate) dht: Dht,
}

impl std::fmt::Debug for DhtHandler {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.write_str("DhtHandler")
  }
}

impl ProtocolHandler for DhtHandler {
  async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
    let visitor = self.guard.visitor(connection);
    while let Some((send, recv)) = visitor.next().await {
      let visitor = visitor.clone();
      let dht = self.dht.clone();
      tokio::spawn(async move {
        // A failed stream concerns only the peer that opened it.
        let _ = serve(dht, &visitor, send, recv).await;
      });
    }
    Ok(())
  }
}

async fn serve(
  dht: Dht,
  visitor: &Visitor,
  mut send: SendStream,
  mut recv: RecvStream,
) -> Result<(), NetError> {
  let bytes = visitor.read(&mut recv, MAX_REQUEST).await?;
  let request = DhtRequest::decode(&bytes).inspect_err(|_| visitor.malformed())?;
  let response = dht.answer(visitor.key(), visitor.route(), request).await;
  send
    .write_all(&response.encode()?)
    .await
    .map_err(stream_error)?;
  send.finish().map_err(stream_error)?;
  let _ = send.stopped().await;
  Ok(())
}
