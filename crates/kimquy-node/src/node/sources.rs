//! The external sources a node reads from and the BitTorrent client they
//! share, started from one configuration and replaced together when the
//! options they come from change.

use std::path::Path;
use std::sync::Arc;

use kimquy_bittorrent::{BitTorrentClient, BitTorrentOptions, BitTorrentSource};
use kimquy_net::Network;
use kimquy_sources::{HttpSource, IrohBlobsSource, PluginSource, Source};

use crate::config::Plugin;
use crate::{NodeConfig, NodeError};

/// Pieces the BitTorrent source downloads, until their range is read.
const BITTORRENT_FOLDER: &str = "bittorrent";

/// What the sources are started from.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct SourceOptions {
  bittorrent: BitTorrentOptions,
  http_proxy: Option<String>,
  /// Whether the HTTP source calls local addresses.
  http_local: bool,
  plugins: Vec<Plugin>,
}

impl SourceOptions {
  pub(super) fn of(config: &NodeConfig, store_folder: &Path) -> Result<Self, NodeError> {
    Ok(Self {
      bittorrent: config.bittorrent(&store_folder.join(BITTORRENT_FOLDER))?,
      http_proxy: config.http_proxy()?,
      http_local: config.http_local()?,
      plugins: config.plugins()?,
    })
  }
}

/// The running sources.
pub(super) struct Sources {
  pub(super) options: SourceOptions,
  /// Built-in sources first, then the plugins.
  pub(super) list: Vec<Arc<dyn Source>>,
  /// The BitTorrent client, which reads `btih` sources and seeds.
  pub(super) bittorrent: Arc<BitTorrentClient>,
}

impl Sources {
  /// The built-in sources, then the source plugins `options` name, each
  /// started and asked for its schemes. Plugins write ranges to `tmp`.
  pub(super) async fn start(
    store_folder: &Path,
    options: SourceOptions,
    network: &Network,
  ) -> Result<Self, NodeError> {
    let bittorrent = Arc::new(BitTorrentClient::new(
      options.bittorrent.clone(),
      tokio::runtime::Handle::current(),
    ));
    let http = match &options.http_proxy {
      Some(proxy) => HttpSource::through(proxy)
        .map_err(|e| NodeError::Config(format!("sources.http.proxy: {e}")))?,
      None if options.http_local => HttpSource::with_local_addresses(),
      None => HttpSource::new(),
    };
    let mut list: Vec<Arc<dyn Source>> = vec![
      Arc::new(http),
      Arc::new(IrohBlobsSource::new(
        network.endpoint().clone(),
        tokio::runtime::Handle::current(),
      )),
      Arc::new(BitTorrentSource::new(Arc::clone(&bittorrent))),
    ];
    for plugin in options.plugins.clone() {
      let scratch = store_folder.join("tmp");
      let started = tokio::task::spawn_blocking(move || {
        PluginSource::start(
          &plugin.name,
          &plugin.command,
          plugin.exposes_address,
          &scratch,
        )
        .map_err(|e| NodeError::Config(format!("sources.{}.command: {e}", plugin.name)))
      })
      .await
      .map_err(|e| NodeError::Unavailable(e.to_string()))??;
      list.push(Arc::new(started));
    }
    Ok(Self {
      options,
      list,
      bittorrent,
    })
  }
}
