//! [`Network`]: a running node endpoint that serves and fetches.

use std::sync::Arc;

use iroh::endpoint::Builder;
use iroh::protocol::Router;
use iroh::{Endpoint, EndpointAddr};

use crate::audit::{AUDIT_ALPN, Answer, Challenge, MAX_ANSWER};
use crate::bans::Guard;
use crate::budget::Budget;
use crate::dht::{self, DHT_ALPN, Dht, DhtHandler, DhtLookup};
use crate::exchange::exchange;
use crate::handler::{AuditHandler, FetchHandler, ProfileHandler, RatingsHandler, WorkHandler};
use crate::limits::Limiter;
use crate::peer::Peer;
use crate::profile::{self, MAX_PROFILE, PROFILE_ALPN, Profile};
use crate::ratings::{MAX_ENCODED, RATINGS_ALPN, Ratings, encode_request};
use crate::work::{MAX_OFFER, Offer, WORK_ALPN, WorkMessage};
use crate::{FETCH_ALPN, NetConfig, NetError, Provider, ServeLimits, bootstrap};

/// A running node endpoint that serves its [`Provider`] and fetches from peers.
pub struct Network {
  router: Router,
  dht: Dht,
  limiter: Arc<Limiter>,
  guard: Guard,
}

impl Network {
  /// Starts an endpoint for `config` that serves `provider`.
  pub async fn bind(config: &NetConfig, provider: Arc<dyn Provider>) -> Result<Self, NetError> {
    Self::bind_with(config, config.endpoint_builder()?, provider).await
  }

  /// Starts an endpoint from a prepared builder, such as one from
  /// [`NetConfig::endpoint_builder`] with test settings added.
  pub async fn bind_with(
    config: &NetConfig,
    builder: Builder,
    provider: Arc<dyn Provider>,
  ) -> Result<Self, NetError> {
    let nonce = match config.pow_nonce {
      Some(nonce) => nonce,
      None => {
        let public_key = *iroh::SecretKey::from_bytes(&config.secret_key)
          .public()
          .as_bytes();
        tokio::task::spawn_blocking(move || dht::find_pow(&public_key))
          .await
          .map_err(|e| NetError::Bind(e.to_string()))?
      }
    };
    let endpoint = builder
      .bind()
      .await
      .map_err(|e| NetError::Bind(e.to_string()))?;
    let dht = Dht::new(endpoint.clone(), nonce, config, Arc::clone(&provider))?;
    endpoint
      .address_lookup()
      .map_err(|e| NetError::Bind(e.to_string()))?
      .add(DhtLookup::new(&dht));
    let limiter = Arc::new(Limiter::new(config.serve));
    let budget = Arc::new(Budget::new());
    let guard = Guard::new(
      config.serve.ban_time,
      config.serve.peer_requests,
      Arc::clone(&provider),
    );
    let router = Router::builder(endpoint)
      .incoming_filter(guard.filter())
      .accept(
        RATINGS_ALPN,
        RatingsHandler {
          guard: guard.clone(),
          provider: Arc::clone(&provider),
        },
      )
      .accept(
        PROFILE_ALPN,
        ProfileHandler {
          guard: guard.clone(),
          provider: Arc::clone(&provider),
        },
      )
      .accept(
        WORK_ALPN,
        WorkHandler {
          guard: guard.clone(),
          provider: Arc::clone(&provider),
          limiter: Arc::clone(&limiter),
        },
      )
      .accept(
        AUDIT_ALPN,
        AuditHandler {
          guard: guard.clone(),
          provider: Arc::clone(&provider),
          budget: Arc::clone(&budget),
        },
      )
      .accept(
        FETCH_ALPN,
        FetchHandler {
          guard: guard.clone(),
          provider,
          limiter: Arc::clone(&limiter),
          budget,
        },
      )
      .accept(
        DHT_ALPN,
        DhtHandler {
          guard: guard.clone(),
          dht: dht.clone(),
        },
      )
      .spawn();
    Ok(Self {
      router,
      dht,
      limiter,
      guard,
    })
  }

  /// Serves within `serve` from now on. Bytes already paced and bans
  /// already given keep their time.
  pub fn set_serve(&self, serve: ServeLimits) {
    self.limiter.set(serve);
    self.guard.set(serve.ban_time, serve.peer_requests);
  }

  /// The node's view of the DHT.
  pub fn dht(&self) -> &Dht {
    &self.dht
  }

  /// An invite string others can use to join the network through this node.
  pub fn invite(&self) -> Result<String, NetError> {
    let record = self
      .dht
      .own_record()
      .ok_or_else(|| NetError::Config("the node has no address yet".into()))?;
    bootstrap::invite(&record)
  }

  /// Joins the DHT through the first sources that answer: `cached` peers
  /// from earlier runs, then `seeds` (parsed invite strings). Returns how
  /// many answered.
  pub async fn join(&self, cached: &[dht::AddressRecord], seeds: &[dht::AddressRecord]) -> usize {
    let addrs: Vec<EndpointAddr> = cached
      .iter()
      .chain(seeds)
      .filter(|r| r.public_key != self.public_key())
      .filter_map(|r| r.endpoint_addr().ok())
      .collect();
    self.dht.bootstrap(&addrs).await
  }

  /// The node's public key, which is also its Iroh endpoint ID. The
  /// node's DHT NodeID is derived from it.
  pub fn public_key(&self) -> [u8; 32] {
    *self.endpoint().id().as_bytes()
  }

  /// How peers reach this node now: its public key with its relay and, unless
  /// relay-only, its direct addresses.
  pub fn addr(&self) -> EndpointAddr {
    self.endpoint().addr()
  }

  /// Waits until the node can be reached: connected to a relay, or bound
  /// for direct connections when it uses no relays.
  pub async fn online(&self) {
    self.endpoint().online().await;
  }

  /// The underlying Iroh endpoint.
  pub fn endpoint(&self) -> &Endpoint {
    self.router.endpoint()
  }

  /// Opens a connection to a peer. A bare public key is resolved through the DHT.
  pub async fn connect(&self, addr: impl Into<EndpointAddr>) -> Result<Peer, NetError> {
    let connection = self
      .endpoint()
      .connect(addr, FETCH_ALPN)
      .await
      .map_err(|e| NetError::Connect(e.to_string()))?;
    Ok(Peer { connection })
  }

  /// Sends `challenge` to the holder at `addr`. Returns `None` when the
  /// holder says it does not have the shard. The caller checks the proofs
  /// and the deadline.
  pub async fn audit(
    &self,
    addr: impl Into<EndpointAddr>,
    challenge: &Challenge,
  ) -> Result<Option<Answer>, NetError> {
    let connection = self
      .endpoint()
      .connect(addr, AUDIT_ALPN)
      .await
      .map_err(|e| NetError::Connect(e.to_string()))?;
    let response = exchange(&connection, &challenge.encode()?, MAX_ANSWER).await?;
    response
      .map(|bytes| {
        let answer = Answer::decode(&bytes)?;
        if answer.nonce != challenge.nonce {
          return Err(NetError::Protocol("the answer echoes another nonce".into()));
        }
        Ok(answer)
      })
      .transpose()
  }

  /// Signs `holders`, each with since when it has passed this node's
  /// audits, with the node's key.
  pub fn sign_ratings(
    &self,
    holders: std::collections::BTreeMap<[u8; 32], u64>,
    time: u64,
  ) -> Result<Ratings, NetError> {
    Ratings::sign(self.endpoint().secret_key(), holders, time)
  }

  /// The ratings of the node `public_key`, signed by it; `None` when it
  /// shares none.
  pub async fn ratings_of(&self, public_key: &[u8; 32]) -> Result<Option<Ratings>, NetError> {
    let key =
      iroh::PublicKey::from_bytes(public_key).map_err(|e| NetError::Protocol(e.to_string()))?;
    let connection = self
      .endpoint()
      .connect(key, RATINGS_ALPN)
      .await
      .map_err(|e| NetError::Connect(e.to_string()))?;
    let Some(bytes) = exchange(&connection, &encode_request()?, MAX_ENCODED).await? else {
      return Ok(None);
    };
    let ratings = Ratings::decode(&bytes)?;
    if ratings.signer != *public_key {
      return Err(NetError::Protocol("ratings signed by another node".into()));
    }
    Ok(Some(ratings))
  }

  /// What the node `public_key` says of itself; `None` when it says nothing.
  /// A node that does not speak the protocol refuses the connection.
  pub async fn profile_of(&self, public_key: &[u8; 32]) -> Result<Option<Profile>, NetError> {
    let key =
      iroh::PublicKey::from_bytes(public_key).map_err(|e| NetError::Protocol(e.to_string()))?;
    let connection = self
      .endpoint()
      .connect(key, PROFILE_ALPN)
      .await
      .map_err(|e| NetError::Connect(e.to_string()))?;
    let answer = exchange(&connection, &profile::encode_request()?, MAX_PROFILE).await?;
    answer.map(|bytes| Profile::decode(&bytes)).transpose()
  }

  /// Does the work the holder at `addr` asks of its readers while they
  /// queue. Returns whether it asked for some and took the proof; a holder
  /// that asks for none, or does not speak the protocol, is no error.
  pub async fn work_for(&self, addr: impl Into<EndpointAddr>) -> Result<bool, NetError> {
    let Ok(connection) = self.endpoint().connect(addr, WORK_ALPN).await else {
      return Ok(false);
    };
    let ask = WorkMessage::Ask.encode()?;
    let Some(offer) = exchange(&connection, &ask, MAX_OFFER).await? else {
      return Ok(false);
    };
    let offer = Offer::decode(&offer)?;
    let me = self.public_key();
    let solved = tokio::task::spawn_blocking(move || offer.solve(&me).map(|nonce| (offer, nonce)))
      .await
      .map_err(|e| NetError::Protocol(e.to_string()))?;
    let Some((offer, nonce)) = solved else {
      return Ok(false);
    };
    let proof = WorkMessage::Proof(offer, nonce).encode()?;
    Ok(exchange(&connection, &proof, 0).await?.is_some())
  }

  /// Closes every connection and stops serving.
  pub async fn shutdown(self) -> Result<(), NetError> {
    self
      .router
      .shutdown()
      .await
      .map_err(|e| NetError::Bind(e.to_string()))
  }
}
