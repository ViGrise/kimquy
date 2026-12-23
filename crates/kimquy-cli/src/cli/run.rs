//! The `run` command.

use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kimquy_api::{Api, Host, NodeState, Places, Restart, guest, http};
use kimquy_node::{Guests, Node, Upkeep};
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;

use super::{error, hex, load_config, stop_requested};

/// The running node, as the web interface sees it.
struct Running {
  state: Mutex<NodeState>,
  restart: Notify,
}

impl Running {
  fn set(&self, state: NodeState) {
    *self.state.lock().unwrap_or_else(|p| p.into_inner()) = state;
  }
}

impl Host for Running {
  fn state(&self) -> NodeState {
    self.state.lock().unwrap_or_else(|p| p.into_inner()).clone()
  }

  fn restart(&self) -> Restart {
    self.set(NodeState::Starting);
    self.restart.notify_one();
    Restart::Done
  }
}

pub fn run(store: &Path, config_path: &Path, interval: u64) -> Result<(), String> {
  let config = load_config(config_path)?;
  if config.subscriptions().is_empty() {
    eprintln!(
      "this node follows no catalog; kimquy catalog follow <catalog-id> adds one and asks how much space to give it"
    );
  }
  let runtime = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
  let ran = runtime.block_on(async {
    let running = Arc::new(Running {
      state: Mutex::new(NodeState::Starting),
      restart: Notify::new(),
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
      let ran = run_node(store, config_path, interval, &running, again, until).await;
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
  /// Serves `router` on `listener`; `name` is what a message calls it.
  fn start(listener: tokio::net::TcpListener, router: http::Router, name: &'static str) -> Self {
    let (stop, mut stopped) = watch::channel(false);
    let task = tokio::spawn(async move {
      let stop = async move {
        let _ = stopped.wait_for(|stopped| *stopped).await;
      };
      if let Err(e) = http::serve(listener, router, stop).await {
        eprintln!("{name} stopped: {e}");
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
  println!("web http://{address}/#{token}");
  if !address.ip().is_loopback() {
    eprintln!(
      "web.listen reaches beyond this machine without encryption; anyone on the way can read the access token"
    );
  }
  let router = http::router(api, &token, files);
  Ok(Server::start(listener, router, "the web interface"))
}

/// Runs the node with the configuration file as it is now, until `until`
/// completes or a command asks the node to restart.
async fn run_node(
  store: &Path,
  config_path: &Path,
  interval: u64,
  running: &Running,
  again: bool,
  until: impl Future<Output = ()>,
) -> Result<(), String> {
  let mut config = load_config(config_path)?;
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
  println!("node {}", hex(&node.network().public_key()));
  match node.network().invite() {
    Ok(invite) => println!("invite {invite}"),
    Err(_) => eprintln!(
      "peers cannot call this node yet: no relay in network.relays answered, and it shows no address of its own"
    ),
  }
  let restarts = node.restart_requests();
  let until = async {
    tokio::select! {
      () = until => {}
      () = restarts.notified() => running.set(NodeState::Starting),
    }
  };
  let mut troubles = Troubles::default();
  let ran = node
    .run_until(Duration::from_secs(interval.max(1)), until, |report| {
      for folder in &report.folders {
        if folder.error.is_some() || folder.published.total > 0 || folder.left.total > 0 {
          super::folder::print_report(folder);
        }
      }
      for line in troubles.changes(report) {
        eprintln!("{line}");
      }
      for (catalog, waiting) in report.waiting.iter().filter(|(_, waiting)| *waiting > 0) {
        eprintln!(
          "catalog {catalog}: {waiting} files wait for your approval; see kimquy catalog review {catalog}"
        );
      }
      for alert in &report.alerts {
        eprintln!(
          "catalog {}: {} of {} holders needed; {} files below their durability target, {} of them rebuildable only from an external source; see kimquy catalog status {}",
          alert.catalog,
          alert.holders,
          alert.needed,
          alert.below_target,
          alert.needs_source,
          alert.catalog
        );
      }
    })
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
  println!("guests http://{address}/");
  let router = guest::router(guests, files.or_else(installed_interface));
  Ok(Server::start(listener, router, "the page for guests"))
}

/// What went wrong in the last round, so a trouble that lasts is told once
/// and its end too.
#[derive(Default)]
struct Troubles(BTreeSet<(String, String)>);

impl Troubles {
  /// The lines to print after a round with `report`.
  fn changes(&mut self, report: &Upkeep) -> Vec<String> {
    let mut found: BTreeSet<(String, String)> = report
      .failed
      .iter()
      .map(|(catalog, reason)| (catalog.to_string(), reason.clone()))
      .collect();
    for (catalog, replication) in &report.replicated {
      if replication.over_quota > 0 {
        let reason = "its storage.quota is used up, so assigned shards are left out";
        found.insert((catalog.to_string(), reason.into()));
      }
    }
    let mut lines: Vec<String> = found
      .difference(&self.0)
      .map(|(catalog, reason)| format!("catalog {catalog}: {reason}"))
      .collect();
    let catalogs = |troubles: &BTreeSet<(String, String)>| -> BTreeSet<String> {
      troubles
        .iter()
        .map(|(catalog, _)| catalog.clone())
        .collect()
    };
    lines.extend(
      catalogs(&self.0)
        .difference(&catalogs(&found))
        .map(|catalog| format!("catalog {catalog}: works again")),
    );
    self.0 = found;
    lines
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use kimquy_catalog::CatalogId;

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

  #[test]
  fn a_trouble_is_told_when_it_starts_and_when_it_ends() {
    let catalog = CatalogId([1; 32]);
    let failing = Upkeep {
      failed: vec![(catalog, "no holder answered".into())],
      ..Upkeep::default()
    };
    let mut troubles = Troubles::default();
    let started = troubles.changes(&failing);
    assert_eq!(started, [format!("catalog {catalog}: no holder answered")]);
    assert!(troubles.changes(&failing).is_empty());
    let ended = troubles.changes(&Upkeep::default());
    assert_eq!(ended, [format!("catalog {catalog}: works again")]);
    assert!(troubles.changes(&Upkeep::default()).is_empty());
  }
}
