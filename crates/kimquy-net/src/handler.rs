//! Protocol handlers that serve fetch and audit requests from a [`Provider`].

use std::fmt;
use std::io;
use std::sync::Arc;

use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::protocol::{AcceptError, ProtocolHandler};

use crate::audit::{Answer, Challenge};
use crate::exchange::respond;
use crate::limits::Limiter;
use crate::protocol::{self, ERROR, FOUND, MAX_REQUEST, NOT_FOUND};
use crate::work::WorkMessage;
use crate::{NetError, Provider, Request, stream_error};

#[derive(Clone)]
pub(crate) struct FetchHandler {
  pub(crate) provider: Arc<dyn Provider>,
  pub(crate) limiter: Arc<Limiter>,
}

impl fmt::Debug for FetchHandler {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("FetchHandler")
  }
}

impl ProtocolHandler for FetchHandler {
  async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
    // Each request has its own stream, so a slow request does not hold up others.
    let peer = *connection.remote_id().as_bytes();
    while let Ok((send, recv)) = connection.accept_bi().await {
      let provider = Arc::clone(&self.provider);
      let limiter = Arc::clone(&self.limiter);
      tokio::spawn(async move {
        // A failed stream concerns only the peer that opened it.
        let _ = serve(provider, &limiter, peer, send, recv).await;
      });
    }
    Ok(())
  }
}

async fn serve(
  provider: Arc<dyn Provider>,
  limiter: &Limiter,
  peer: [u8; 32],
  send: SendStream,
  mut recv: RecvStream,
) -> Result<(), NetError> {
  let request = recv.read_to_end(MAX_REQUEST).await.map_err(stream_error)?;
  let (status, payload) = match Request::decode(&request) {
    Err(e) => (ERROR, e.to_string().into_bytes()),
    Ok(request) => {
      let holder = provider.audited_holder(&peer);
      match tokio::task::spawn_blocking(move || answer(provider.as_ref(), request)).await {
        Ok(Ok(Some(bytes))) => {
          limiter.wait(peer, holder, bytes.len()).await;
          (FOUND, bytes)
        }
        Ok(Ok(None)) => (NOT_FOUND, Vec::new()),
        // Provider errors stay on this node: they may name local paths.
        Ok(Err(_)) | Err(_) => (ERROR, b"the peer could not read it".to_vec()),
      }
    }
  };
  respond(send, status, &payload).await
}

fn answer(provider: &dyn Provider, request: Request) -> io::Result<Option<Vec<u8>>> {
  match request {
    Request::Object(hash) => provider.object(&hash),
    Request::Shard(id) => provider.shard(id),
    Request::Head(catalog) => provider.head(&catalog),
    Request::Held(content) => protocol::encode_held(provider.held(&content)?)
      .map(Some)
      .map_err(io::Error::other),
  }
}

#[derive(Clone)]
pub(crate) struct WorkHandler {
  pub(crate) provider: Arc<dyn Provider>,
  pub(crate) limiter: Arc<Limiter>,
}

impl fmt::Debug for WorkHandler {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("WorkHandler")
  }
}

impl ProtocolHandler for WorkHandler {
  async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
    let peer = *connection.remote_id().as_bytes();
    while let Ok((send, mut recv)) = connection.accept_bi().await {
      let Ok(message) = recv.read_to_end(MAX_REQUEST).await else {
        continue;
      };
      let minute = crate::dht::now() / 60;
      let holder = self.provider.audited_holder(&peer);
      let (status, payload) = match WorkMessage::decode(&message) {
        Err(e) => (ERROR, e.to_string().into_bytes()),
        Ok(WorkMessage::Ask) => {
          let offer = self.limiter.offer(&peer, minute).filter(|_| !holder);
          match offer.map(|offer| offer.encode()) {
            Some(Ok(bytes)) => (FOUND, bytes),
            _ => (NOT_FOUND, Vec::new()),
          }
        }
        Ok(WorkMessage::Proof(offer, nonce)) => {
          if self.limiter.accept(&peer, &offer, nonce, minute) {
            (FOUND, Vec::new())
          } else {
            (NOT_FOUND, Vec::new())
          }
        }
      };
      let _ = respond(send, status, &payload).await;
    }
    Ok(())
  }
}

#[derive(Clone)]
pub(crate) struct RatingsHandler {
  pub(crate) provider: Arc<dyn Provider>,
}

impl fmt::Debug for RatingsHandler {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("RatingsHandler")
  }
}

impl ProtocolHandler for RatingsHandler {
  async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
    while let Ok((send, mut recv)) = connection.accept_bi().await {
      let Ok(request) = recv.read_to_end(MAX_REQUEST).await else {
        continue;
      };
      let (status, payload) = match crate::ratings::decode_request(&request) {
        Err(e) => (ERROR, e.to_string().into_bytes()),
        Ok(()) => match self.provider.ratings() {
          Some(bytes) => (FOUND, bytes),
          None => (NOT_FOUND, Vec::new()),
        },
      };
      let _ = respond(send, status, &payload).await;
    }
    Ok(())
  }
}

#[derive(Clone)]
pub(crate) struct AuditHandler {
  pub(crate) provider: Arc<dyn Provider>,
}

impl fmt::Debug for AuditHandler {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("AuditHandler")
  }
}

impl ProtocolHandler for AuditHandler {
  async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
    while let Ok((send, mut recv)) = connection.accept_bi().await {
      let provider = Arc::clone(&self.provider);
      tokio::spawn(async move {
        let Ok(request) = recv.read_to_end(MAX_REQUEST).await else {
          return;
        };
        let (status, payload) = match Challenge::decode(&request) {
          Err(e) => (ERROR, e.to_string().into_bytes()),
          Ok(challenge) => {
            match tokio::task::spawn_blocking(move || prove(provider.as_ref(), challenge)).await {
              Ok(Ok(Some(bytes))) => (FOUND, bytes),
              Ok(Ok(None)) => (NOT_FOUND, Vec::new()),
              Ok(Err(e)) => (ERROR, e.to_string().into_bytes()),
              Err(_) => (ERROR, b"the peer could not read it".to_vec()),
            }
          }
        };
        let _ = respond(send, status, &payload).await;
      });
    }
    Ok(())
  }
}

/// Answers a challenge from the shard the provider holds, rehashing it to
/// build the proofs.
fn prove(provider: &dyn Provider, challenge: Challenge) -> Result<Option<Vec<u8>>, NetError> {
  let shard = provider
    .shard(challenge.shard)
    .map_err(|_| NetError::Remote("the peer could not read it".into()))?;
  let Some(shard) = shard else {
    return Ok(None);
  };
  let proofs = kimquy_content::proof::prove_chunks(&shard, &challenge.chunks)
    .ok_or_else(|| NetError::Protocol("a chunk lies past the end of the shard".into()))?;
  Answer {
    nonce: challenge.nonce,
    proofs,
  }
  .encode()
  .map(Some)
}
