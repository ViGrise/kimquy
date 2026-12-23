//! Outgoing requests to other nodes and the connections they use.

use std::net::IpAddr;
use std::time::{Duration, Instant};

use iroh::EndpointAddr;
use iroh::endpoint::Connection;

use super::message::MAX_RESPONSE;
use super::{
  DHT_ALPN, Dht, DhtRequest, DhtResponse, IDLE_FOR, MAX_CONNECTIONS, NodeId, Query, lock,
};
use crate::peer::seen_at;
use crate::{NetError, stream_error};

/// How long a node may take to answer one request; it allows for one relay hop.
const RPC_TIMEOUT: Duration = Duration::from_secs(5);

impl Dht {
  /// Sends one request and learns the peer's contact from the answer.
  pub(super) async fn rpc(
    &self,
    addr: &EndpointAddr,
    query: Query,
  ) -> Result<DhtResponse, NetError> {
    let request = DhtRequest {
      from: self.own_record(),
      query,
    };
    let result = tokio::time::timeout(RPC_TIMEOUT, self.exchange(addr, &request)).await;
    let (response, seen_at) = match result {
      Ok(Ok(answered)) => answered,
      Ok(Err(e)) => {
        self.unreachable(addr);
        return Err(e);
      }
      Err(_) => {
        self.unreachable(addr);
        return Err(NetError::Stream("the peer did not answer in time".into()));
      }
    };
    lock(&self.inner.unreachable).remove(&NodeId::of(addr.id.as_bytes()));
    if let Some(from) = &response.from
      && from.public_key == *addr.id.as_bytes()
    {
      lock(&self.inner.table).insert(from.clone(), seen_at);
    }
    Ok(response)
  }

  fn unreachable(&self, addr: &EndpointAddr) {
    lock(&self.inner.connections).remove(addr.id.as_bytes());
    lock(&self.inner.unreachable).insert(NodeId::of(addr.id.as_bytes()), Instant::now());
  }

  /// The answer, and the IP address it came from on a direct path.
  async fn exchange(
    &self,
    addr: &EndpointAddr,
    request: &DhtRequest,
  ) -> Result<(DhtResponse, Option<IpAddr>), NetError> {
    let connection = self.connection(addr).await?;
    let (mut send, mut recv) = connection.open_bi().await.map_err(stream_error)?;
    send
      .write_all(&request.encode()?)
      .await
      .map_err(stream_error)?;
    send.finish().map_err(stream_error)?;
    let bytes = recv.read_to_end(MAX_RESPONSE).await.map_err(stream_error)?;
    Ok((DhtResponse::decode(&bytes)?, seen_at(&connection)))
  }

  async fn connection(&self, addr: &EndpointAddr) -> Result<Connection, NetError> {
    let key = *addr.id.as_bytes();
    if let Some((connection, used)) = lock(&self.inner.connections).get_mut(&key)
      && connection.close_reason().is_none()
    {
      *used = Instant::now();
      return Ok(connection.clone());
    }
    let connection = self
      .inner
      .endpoint
      .connect(self.any_relay(addr.clone()), DHT_ALPN)
      .await
      .map_err(|e| NetError::Connect(e.to_string()))?;
    lock(&self.inner.connections).insert(key, (connection.clone(), Instant::now()));
    self.close_idle();
    Ok(connection)
  }

  /// Closes connections that carried no request for a while, and those used
  /// longest ago when there are too many. A lookup reaches many nodes once,
  /// and each connection costs both ends memory and heartbeats.
  pub(super) fn close_idle(&self) {
    let mut connections = lock(&self.inner.connections);
    let mut by_use: Vec<_> = connections
      .iter()
      .map(|(key, (_, used))| (*used, *key))
      .collect();
    by_use.sort_unstable();
    let extra = by_use.len().saturating_sub(MAX_CONNECTIONS);
    for (n, (used, key)) in by_use.into_iter().enumerate() {
      if (n < extra || used.elapsed() > IDLE_FOR)
        && let Some((connection, _)) = connections.remove(&key)
      {
        connection.close(0u32.into(), b"idle");
      }
    }
  }
}
