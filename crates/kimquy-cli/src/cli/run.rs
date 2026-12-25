//! The `run` command.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kimquy_api::{Api, Host, NodeState, Places, Restart, guest, http};
use kimquy_node::{Guests, Node, NodeConfig, NodeError};
use kimquy_telemetry::{Logs, TERMINAL_ONLY};
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;

use super::args::{LogArgs, LogFormat};
use super::{error, load_config, stop_requested};

// Printed before text logs alone, so JSON logs stay one object on each line.
const BANNER: &str = r"
 _  _____ __  __  ___  _   ___   __
| |/ /_ _|  \/  |/ _ \| | | \ \ / /
| ' / | || |\/| | | | | | | |\ V /
| . \ | || |  | | |_| | |_| | | |
|_|\_\___|_|  |_|\__\_\\___/  |_|
";

/// The running node, as the web interface sees it.
struct Running {
  state: Mutex<NodeState>,
  restart: Notify,
  /// Counts what the web interface may show differently.
  changes: watch::Sender<u64>,
}

impl Running {
  fn set(&self, state: NodeState) {
    *self.state.lock().unwrap_or_else(|p| p.into_inner()) = state;
    self.touch();
  }

  fn touch(&self) {
    self
      .changes
      .send_modify(|count| *count = count.wrapping_add(1));
  }
}

impl Host for Running {
  fn state(&self) -> NodeState {
    self.state.lock().unwrap_or_else(|p| p.into_inner()).clone()
  }

  fn changes(&self) -> Option<watch::Receiver<u64>> {
    Some(self.changes.subscribe())
  }

  fn restart(&self) -> Restart {
    self.set(NodeState::Starting);
    self.restart.notify_one();
    Restart::Done
  }
}

pub fn run(store: &Path, config_path: &Path, interval: u64, log: &LogArgs) -> Result<(), String> {
  let logs = super::logs(log)?;
  if log.log_format == LogFormat::Text {
    println!("{BANNER}");
  }
  let first = NodeConfig::write_first(config_path);
  let config = load_config(config_path)?;
  follow(&logs, &config, store)?;
  log_places(config_path, &first);
  if config.subscriptions().is_empty() {
    tracing::info!(
      "This node follows no catalog; kimquy catalog follow <catalog-id> adds one and asks how much space to give it"
    );
  }
  let runtime = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
  let ran = runtime.block_on(async {
    let running = Arc::new(Running {
      state: Mutex::new(NodeState::Starting),
      restart: Notify::new(),
      changes: watch::Sender::new(0),
    });
    let mut web = Web::default();
    let stopping = stop_requested();
    tokio::pin!(stopping);
    let mut again = false;
    let ran = loop {
      if let Err(e) = web.follow(store, config_path, &running).await {
        break Err(e);
      }
      let restart = running.restart.notified();
      let mut asked_to_stop = false;
      let until = async {
        tokio::select! {
          () = &mut stopping => asked_to_stop = true,
          () = restart => {}
        }
      };
      let places = (store, config_path);
      let ran = run_node(places, interval, &logs, &running, again, until).await;
      again = true;
      if ran.is_err() || asked_to_stop {
        break ran;
      }
    };
    // Calls that wait for the node to start learn that it will not.
    running.set(NodeState::Failed {
      reason: "it was asked to stop".into(),
    });
    if let Some(server) = web.server.take() {
      server.stop().await;
    }
    ran
  });
  // Threads that still compress a file have nothing to finish: what they
  // leave in the store folder is removed at the next start.
  runtime.shutdown_background();
  ran
}

/// Writes the logs as `config` says.
fn follow(logs: &Logs, config: &NodeConfig, store: &Path) -> Result<(), String> {
  let (level, folder, keep) = config.log(store).map_err(error)?;
  logs.follow(&level, &folder, keep);
  Ok(())
}

/// Logs where the program works and what configures it.
fn log_places(config: &Path, first: &Result<bool, NodeError>) {
  match std::env::current_dir() {
    Ok(folder) => tracing::info!("Working directory {}", folder.display()),
    Err(error) => tracing::warn!("Working directory is unavailable: {error}"),
  }
  let config = config.display();
  match first {
    Ok(false) => tracing::info!("Using configuration file {config}"),
    Ok(true) => tracing::info!("Wrote a first configuration file {config}, which sets no option"),
    Err(error) => tracing::warn!(
      %error,
      "No configuration file {config}, and none can be written: every option has its default"
    ),
  }
}

/// The files of the web interface that were installed with this program: the
/// folder `web` beside it, or `share/kimquy/web` under the same prefix.
fn installed_interface() -> Option<PathBuf> {
  let program = std::env::current_exe().ok()?;
  interface_beside(program.parent()?)
}

fn interface_beside(folder: &Path) -> Option<PathBuf> {
  [folder.join("web"), folder.join("../share/kimquy/web")]
    .into_iter()
    .find(|files| files.join("index.html").is_file())
}

/// A server that can be told to stop.
struct Server {
  stop: watch::Sender<bool>,
  task: JoinHandle<()>,
}

/// How long the answers under way have to end when a server stops.
const LAST_ANSWERS: Duration = Duration::from_secs(5);

impl Server {
  /// Serves `site` on `listener`; `name` is what a message calls it.
  fn start(
    listener: tokio::net::TcpListener,
    site: impl Into<http::Site>,
    name: &'static str,
  ) -> Self {
    let site = site.into();
    let (stop, mut stopped) = watch::channel(false);
    let task = tokio::spawn(async move {
      let stop = async move {
        let _ = stopped.wait_for(|stopped| *stopped).await;
      };
      if let Err(e) = http::serve(listener, site, stop).await {
        tracing::error!(server = name, error = %e, "A server stopped");
      }
    });
    Self { stop, task }
  }

  /// Takes no more connections, closes the idle ones, and gives answers a
  /// moment to end: a paused download would never end.
  async fn stop(mut self) {
    let _ = self.stop.send(true);
    if tokio::time::timeout(LAST_ANSWERS, &mut self.task)
      .await
      .is_err()
    {
      self.task.abort();
    }
  }
}

/// The web interface, which stays up while the node restarts.
#[derive(Default)]
struct Web {
  /// `web.listen` and `web.files` as it was started with.
  options: Option<(SocketAddr, Option<PathBuf>)>,
  server: Option<Server>,
}

impl Web {
  /// Serves the interface as the configuration file has it now, before the
  /// node starts or starts again.
  async fn follow(
    &mut self,
    store: &Path,
    config_path: &Path,
    running: &Arc<Running>,
  ) -> Result<(), String> {
    let options = load_config(config_path)?.web().map_err(error)?;
    if options == self.options {
      return Ok(());
    }
    if let Some(server) = self.server.take() {
      server.stop().await;
    }
    if let Some((listen, files)) = options.clone() {
      let places = Places {
        store: store.to_path_buf(),
        config: config_path.to_path_buf(),
      };
      let api = Api::new(places, Arc::clone(running) as Arc<dyn Host>);
      let files = files.or_else(installed_interface);
      self.server = Some(serve_web(api, listen, files).await?);
    }
    self.options = options;
    Ok(())
  }
}

/// Serves the web interface.
async fn serve_web(api: Api, listen: SocketAddr, files: Option<PathBuf>) -> Result<Server, String> {
  std::fs::create_dir_all(&api.places().store).map_err(|e| e.to_string())?;
  let token = http::access_token(&api.places().store).map_err(|e| e.to_string())?;
  let listener = tokio::net::TcpListener::bind(listen)
    .await
    .map_err(|e| format!("web.listen = \"{listen}\": {e}"))?;
  let address = listener.local_addr().map_err(|e| e.to_string())?;
  tracing::info!("Serving the web interface on {address}");
  tracing::info!(
    target: TERMINAL_ONLY,
    "Open the web interface at http://{address}/#{token}"
  );
  if !address.ip().is_loopback() {
    tracing::warn!(
      "web.listen reaches beyond this machine without encryption; anyone on the way can read the access token"
    );
  }
  let site = http::router(api, &token, files);
  Ok(Server::start(listener, site, "the web interface"))
}

/// Runs the node with the configuration file as it is now, until `until`
/// completes or a command asks the node to restart.
async fn run_node(
  (store, config_path): (&Path, &Path),
  interval: u64,
  logs: &Logs,
  running: &Running,
  again: bool,
  until: impl Future<Output = ()>,
) -> Result<(), String> {
  let mut config = load_config(config_path)?;
  follow(logs, &config, store)?;
  // The node reads each PDF file it indexes in a process of its own.
  if let Ok(program) = std::env::current_exe() {
    config = config.with_pdf_reader(program, vec!["pdf-text".into()]);
  }
  let files = config.web_files().map_err(error)?;
  tokio::pin!(until);
  let started = async {
    if again {
      Node::start_again(store, config).await
    } else {
      Node::start(store, config).await
    }
  };
  let mut node = tokio::select! {
    node = started => node.map_err(error)?,
    () = &mut until => return Ok(()),
  };
  let page = match node.config().guest_listen().map_err(error)? {
    Some(listen) => Some(serve_guests(node.guests(), listen, files).await?),
    None => None,
  };
  running.set(NodeState::Running { external: false });
  let restarts = node.restart_requests();
  let mut changes = node.changes();
  let telling = async {
    while changes.changed().await.is_ok() {
      running.touch();
    }
    std::future::pending::<()>().await;
  };
  let until = async {
    tokio::select! {
      () = until => {}
      () = telling => {}
      () = restarts.notified() => running.set(NodeState::Starting),
    }
  };
  let ran = node
    .run_until(Duration::from_secs(interval.max(1)), until, |_| {})
    .await
    .map_err(error);
  if let Some(page) = page {
    page.stop().await;
  }
  ran
}

/// Serves the page for guests.
async fn serve_guests(
  guests: Arc<Guests>,
  listen: SocketAddr,
  files: Option<PathBuf>,
) -> Result<Server, String> {
  let listener = tokio::net::TcpListener::bind(listen)
    .await
    .map_err(|e| format!("guest.listen = \"{listen}\": {e}"))?;
  let address = listener.local_addr().map_err(|e| e.to_string())?;
  tracing::info!("Serving the page for guests at http://{address}/");
  let router = guest::router(guests, files.or_else(installed_interface));
  Ok(Server::start(listener, router, "the page for guests"))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_interface_is_found_where_archives_and_packages_put_it() -> std::io::Result<()> {
    let prefix = tempfile::tempdir()?;
    let programs = prefix.path().join("bin");
    std::fs::create_dir_all(&programs)?;
    assert_eq!(interface_beside(&programs), None);
    for place in ["share/kimquy/web", "bin/web"] {
      let files = prefix.path().join(place);
      std::fs::create_dir_all(&files)?;
      std::fs::write(files.join("index.html"), place)?;
      let found = interface_beside(&programs).ok_or(std::io::ErrorKind::NotFound)?;
      assert_eq!(std::fs::read_to_string(found.join("index.html"))?, place);
    }
    Ok(())
  }
}
