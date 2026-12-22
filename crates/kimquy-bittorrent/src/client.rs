//! The node's BitTorrent client: one session, with one peer ID and one DHT
//! node, that reads `btih` sources and seeds what the node keeps.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use kimquy_sources::SourceError;
use librqbit::dht::DhtPersistenceConfig;
use librqbit::limits::LimitsConfig;
use librqbit::{DhtSessionConfig, ListenerOptions, Session, SessionOptions};
use tokio::runtime::Handle;
use tokio::sync::OnceCell;

use crate::seed::Share;

/// How the BitTorrent client reaches peers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitTorrentOptions {
  /// Where downloaded pieces are kept until their range is read.
  pub folder: PathBuf,
  /// Whether peers are found through the Mainline DHT.
  pub dht: bool,
  /// Peers to ask first for every torrent, besides those the DHT and the
  /// trackers name.
  pub peers: Vec<SocketAddr>,
  /// The address the client accepts peers on; seeding needs one. `None`
  /// makes only outgoing connections.
  pub listen: Option<SocketAddr>,
  /// Bytes per second the client uploads; 0 for no limit.
  pub upload_rate: u64,
  /// Bytes per second the client downloads; 0 for no limit.
  pub download_rate: u64,
}

/// A BitTorrent client whose session starts on first use.
pub struct BitTorrentClient {
  pub(crate) options: BitTorrentOptions,
  pub(crate) runtime: Handle,
  session: OnceCell<Arc<Session>>,
  /// What the client seeds of each infohash, apart from torrents it reads
  /// from.
  seeded: Mutex<HashMap<[u8; 20], Share>>,
  /// Held while a source read has a torrent open. A session holds an
  /// infohash once, so reading one takes it over from seeding.
  pub(crate) reading: tokio::sync::Mutex<()>,
}

/// File in the client's folder that keeps its DHT node ID, port and routing
/// table across runs.
const DHT_FILE: &str = "dht.json";

pub(crate) fn unavailable(e: impl std::fmt::Display) -> SourceError {
  SourceError::Unavailable(e.to_string())
}

fn rate(bytes_per_second: u64) -> Option<NonZeroU32> {
  NonZeroU32::new(u32::try_from(bytes_per_second).unwrap_or(u32::MAX))
}

impl BitTorrentClient {
  /// A client that starts its session on `runtime` when first used.
  pub fn new(options: BitTorrentOptions, runtime: Handle) -> Self {
    Self {
      options,
      runtime,
      session: OnceCell::new(),
      seeded: Mutex::default(),
      reading: tokio::sync::Mutex::default(),
    }
  }

  pub(crate) fn seeded(&self) -> MutexGuard<'_, HashMap<[u8; 20], Share>> {
    self.seeded.lock().unwrap_or_else(|p| p.into_inner())
  }

  pub(crate) async fn session(&self) -> Result<&Arc<Session>, SourceError> {
    self
      .session
      .get_or_try_init(|| async {
        std::fs::create_dir_all(&self.options.folder)?;
        let options = SessionOptions {
          // The DHT state stays in the client's folder: the default place is
          // one per account, which only one client at a time may hold.
          dht: self.options.dht.then(|| DhtSessionConfig {
            persistence: Some(DhtPersistenceConfig {
              config_filename: Some(self.options.folder.join(DHT_FILE)),
              ..Default::default()
            }),
            ..Default::default()
          }),
          persistence: None,
          listen: self.options.listen.map(|listen_addr| ListenerOptions {
            listen_addr,
            enable_upnp_port_forwarding: false,
            ..Default::default()
          }),
          ratelimits: LimitsConfig {
            upload_bps: rate(self.options.upload_rate),
            download_bps: rate(self.options.download_rate),
          },
          disable_local_service_discovery: true,
          ..Default::default()
        };
        Session::new_with_opts(self.options.folder.clone(), options)
          .await
          .map_err(unavailable)
      })
      .await
  }

  /// The session, once it runs.
  pub(crate) fn opened(&self) -> Option<&Arc<Session>> {
    self.session.get()
  }

  /// Stops the session, if it runs: every torrent, and the address it
  /// accepts peers on.
  pub async fn stop(&self) {
    if let Some(session) = self.session.get() {
      session.stop().await;
    }
  }

  /// The address the client accepts peers on, once its session runs.
  pub fn listen_addr(&self) -> Option<SocketAddr> {
    self.session.get().and_then(|s| s.listen_addr())
  }
}
