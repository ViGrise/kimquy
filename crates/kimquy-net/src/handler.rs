//! Protocol handlers that serve fetch and audit requests from a [`Provider`].

use std::fmt;
use std::io;
use std::sync::Arc;
use std::time::Instant;

use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::protocol::{AcceptError, ProtocolHandler};

use crate::audit::{Answer, Challenge};
use crate::bans::{Guard, Visitor};
use crate::budget::Budget;
use crate::exchange::respond;
use crate::limits::Limiter;
use crate::protocol::{self, ERROR, FOUND, MAX_REQUEST, MAX_SHARD, NOT_FOUND, OBJECT_PART};
use crate::work::WorkMessage;
use crate::{NetError, Provider, Request, ServedShard};

#[derive(Clone)]
pub(crate) struct FetchHandler {
  pub(crate) guard: Guard,
  pub(crate) provider: Arc<dyn Provider>,
  pub(crate) limiter: Arc<Limiter>,
  pub(crate) budget: Arc<Budget>,
}

impl fmt::Debug for FetchHandler {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("FetchHandler")
  }
}

impl ProtocolHandler for FetchHandler {
  async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
    // Each request has its own stream, so a slow request does not hold up others.
    let visitor = self.guard.visitor(connection);
    while let Some((send, recv)) = visitor.next().await {
      let visitor = visitor.clone();
      let provider = Arc::clone(&self.provider);
      let limiter = Arc::clone(&self.limiter);
      let budget = Arc::clone(&self.budget);
      tokio::spawn(async move {
        // A failed stream concerns only the peer that opened it.
        let _ = serve(provider, (&limiter, &budget), &visitor, send, recv).await;
      });
    }
    Ok(())
  }
}

async fn serve(
  provider: Arc<dyn Provider>,
  (limiter, budget): (&Limiter, &Budget),
  visitor: &Visitor,
  send: SendStream,
  mut recv: RecvStream,
) -> Result<(), NetError> {
  let peer = visitor.key();
  // Holds the memory of the answer until it went out.
  let mut share = None;
  let request = visitor.read(&mut recv, MAX_REQUEST).await?;
  let mut shard = None;
  let (status, payload) = match Request::decode(&request) {
    Err(e) => refuse(visitor, &e),
    Ok(request) => {
      if let Request::Shard(id) = &request {
        shard = Some(*id);
      }
      let holder = provider.audited_holder(&peer);
      let sizes = Arc::clone(&provider);
      let most = tokio::task::spawn_blocking(move || most_bytes(sizes.as_ref(), &request));
      let most = most.await.unwrap_or(MAX_SHARD);
      let share = share.insert(budget.share(peer, holder, most).await);
      let provider = Arc::clone(&provider);
      match tokio::task::spawn_blocking(move || answer(provider.as_ref(), request)).await {
        Ok(Ok(Some(bytes))) => {
          share.shrink(bytes.len());
          tokio::select! {
            () = limiter.wait(peer, holder, bytes.len()) => {}
            _ = send.stopped() => return Ok(()),
          }
          (FOUND, bytes)
        }
        Ok(Ok(None)) => (NOT_FOUND, Vec::new()),
        // Provider errors stay on this node: they may name local paths.
        Ok(Err(_)) | Err(_) => (ERROR, b"the peer could not read it".to_vec()),
      }
    }
  };
  let began = Instant::now();
  respond(send, status, &payload).await?;
  if let Some(id) = shard.filter(|_| status == FOUND) {
    provider.served(ServedShard {
      id,
      peer,
      route: visitor.route(),
      bytes: payload.len(),
      began,
    });
  }
  Ok(())
}

/// The most bytes the answer to `request` takes.
fn most_bytes(provider: &dyn Provider, request: &Request) -> usize {
  let known = match request {
    Request::Shard(id) => provider.shard_size(*id),
    _ => None,
  };
  known.map_or(request.max_response(), |size| size.min(MAX_SHARD))
}

/// Counts a malformed message and answers it with what is wrong.
fn refuse(visitor: &Visitor, error: &NetError) -> (u8, Vec<u8>) {
  visitor.malformed();
  (ERROR, error.to_string().into_bytes())
}

fn answer(provider: &dyn Provider, request: Request) -> io::Result<Option<Vec<u8>>> {
  match request {
    Request::Object(hash, from) => provider.object_part(&hash, from, OBJECT_PART),
    Request::Shard(id) => provider.shard(id),
    Request::Head(catalog) => provider.head(&catalog),
    Request::Held(content, from) => protocol::encode_held(provider.held(&content, from)?)
      .map(Some)
      .map_err(io::Error::other),
  }
}

#[derive(Clone)]
pub(crate) struct WorkHandler {
  pub(crate) guard: Guard,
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
    let visitor = self.guard.visitor(connection);
    let peer = visitor.key();
    while let Some((send, mut recv)) = visitor.next().await {
      let Ok(message) = visitor.read(&mut recv, MAX_REQUEST).await else {
        continue;
      };
      let minute = crate::dht::now() / 60;
      let holder = self.provider.audited_holder(&peer);
      let (status, payload) = match WorkMessage::decode(&message) {
        Err(e) => refuse(&visitor, &e),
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
  pub(crate) guard: Guard,
  pub(crate) provider: Arc<dyn Provider>,
}

impl fmt::Debug for RatingsHandler {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("RatingsHandler")
  }
}

impl ProtocolHandler for RatingsHandler {
  async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
    let visitor = self.guard.visitor(connection);
    while let Some((send, mut recv)) = visitor.next().await {
      let Ok(request) = visitor.read(&mut recv, MAX_REQUEST).await else {
        continue;
      };
      let (status, payload) = match crate::ratings::decode_request(&request) {
        Err(e) => refuse(&visitor, &e),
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
pub(crate) struct ProfileHandler {
  pub(crate) guard: Guard,
  pub(crate) provider: Arc<dyn Provider>,
}

impl fmt::Debug for ProfileHandler {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("ProfileHandler")
  }
}

impl ProtocolHandler for ProfileHandler {
  async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
    let visitor = self.guard.visitor(connection);
    while let Some((send, mut recv)) = visitor.next().await {
      let Ok(request) = visitor.read(&mut recv, MAX_REQUEST).await else {
        continue;
      };
      let (status, payload) = match crate::profile::decode_request(&request) {
        Err(e) => refuse(&visitor, &e),
        Ok(()) => match self.provider.profile() {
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
  pub(crate) guard: Guard,
  pub(crate) provider: Arc<dyn Provider>,
  pub(crate) budget: Arc<Budget>,
}

impl fmt::Debug for AuditHandler {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("AuditHandler")
  }
}

impl ProtocolHandler for AuditHandler {
  async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
    let visitor = self.guard.visitor(connection);
    while let Some((send, mut recv)) = visitor.next().await {
      let visitor = visitor.clone();
      let provider = Arc::clone(&self.provider);
      let budget = Arc::clone(&self.budget);
      tokio::spawn(async move {
        let Ok(request) = visitor.read(&mut recv, MAX_REQUEST).await else {
          return;
        };
        let (status, payload) = match Challenge::decode(&request) {
          Err(e) => refuse(&visitor, &e),
          Ok(challenge) => {
            // The whole shard is read to prove a few chunks of it.
            let holder = provider.audited_holder(&visitor.key());
            let most = most_bytes(provider.as_ref(), &Request::Shard(challenge.shard));
            let _share = budget.share(visitor.key(), holder, most).await;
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
