//! The node behind the window: one the app runs, or one that runs already.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use kimquy_api::{Host, NodeState, Places, Restart};
use kimquy_node::{CONTROL_FILE, ControlClient, Node, NodeConfig, NodeError};
use kimquy_telemetry::Logs;
use tauri::{AppHandle, Emitter};
use tokio::sync::oneshot;

use crate::PDF_TEXT;

/// Event the page gets when the node's state changes or the node did something
/// that the page shows.
const CHANGED: &str = "node-changed";

/// Time between two rounds of upkeep. Changes run a round at once.
const INTERVAL: Duration = Duration::from_secs(600);

/// The least time between two of these events while the node runs.
const REST: Duration = Duration::from_millis(300);

/// How long a node that another program runs may be away after it was
/// asked to restart, before the app runs one of its own.
const RESTART_WAIT: Duration = Duration::from_secs(60);

/// The places the `kimquy` command uses for the same person.
pub fn places_of_this_user() -> Result<Places, String> {
  let home = std::env::home_dir().ok_or("this account has no home folder")?;
  let place = |variable: &str, name: &str| {
    std::env::var_os(variable).map_or_else(|| home.join("kimquy").join(name), PathBuf::from)
  };
  Ok(Places {
    store: place("KIMQUY_STORE", "store"),
    config: place("KIMQUY_CONFIG", "kimquy.toml"),
  })
}

/// A node this app runs.
struct Running {
  stop: oneshot::Sender<()>,
  thread: JoinHandle<()>,
}

/// When the node another program runs was asked to restart, with its
/// control file then: the node that comes back writes a new one.
type RestartAsked = (Instant, Option<Vec<u8>>);

/// Runs the app's node, or finds the one that runs already. Clones share
/// one node.
#[derive(Clone)]
pub struct NodeHost {
  places: Places,
  app: AppHandle,
  logs: Arc<Logs>,
  state: Arc<Mutex<NodeState>>,
  running: Arc<Mutex<Option<Running>>>,
  restarted_elsewhere: Arc<Mutex<Option<RestartAsked>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
  mutex
    .lock()
    .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl NodeHost {
  /// A host that runs nothing yet.
  pub fn new(places: Places, app: AppHandle, logs: Logs) -> Self {
    Self {
      places,
      app,
      logs: Arc::new(logs),
      state: Arc::new(Mutex::new(NodeState::Starting)),
      running: Arc::default(),
      restarted_elsewhere: Arc::default(),
    }
  }

  /// Uses the node that runs on the store folder, or runs one.
  pub fn start(&self) {
    let mut running = lock(&self.running);
    if running.as_ref().is_some_and(|r| !r.thread.is_finished()) {
      return;
    }
    if let Ok(Some(_)) = ControlClient::connect(&self.places.store) {
      set(
        &self.state,
        &self.app,
        NodeState::Running { external: true },
      );
      return;
    }
    set(&self.state, &self.app, NodeState::Starting);
    let (stop, stopped) = oneshot::channel();
    let (places, state, app, logs) = (
      self.places.clone(),
      Arc::clone(&self.state),
      self.app.clone(),
      Arc::clone(&self.logs),
    );
    let thread = std::thread::spawn(move || {
      if let Err(e) = run_node(&places, &logs, &state, &app, stopped) {
        tracing::error!(error = %e, "The node failed");
        set(
          &state,
          &app,
          NodeState::Failed {
            reason: e.to_string(),
          },
        );
      }
    });
    *running = Some(Running { stop, thread });
  }

  /// The control file of the node running on the store folder.
  fn control_file(&self) -> Option<Vec<u8>> {
    std::fs::read(self.places.store.join(CONTROL_FILE)).ok()
  }

  /// Stops the node this app runs, and waits until it closed its store.
  pub fn stop(&self) {
    if let Some(Running { stop, thread }) = lock(&self.running).take() {
      let _ = stop.send(());
      let _ = thread.join();
    }
  }
}

impl Host for NodeHost {
  fn state(&self) -> NodeState {
    let state = lock(&self.state).clone();
    if state != (NodeState::Running { external: true }) {
      return state;
    }
    let answers = matches!(ControlClient::connect(&self.places.store), Ok(Some(_)));
    let restarting = lock(&self.restarted_elsewhere).clone();
    if let Some((asked, before)) = restarting {
      let back = answers && self.control_file() != before;
      if !back && asked.elapsed() < RESTART_WAIT {
        return NodeState::Starting;
      }
      *lock(&self.restarted_elsewhere) = None;
    }
    if answers {
      return state;
    }
    // The program that ran the node ended, so the app runs one.
    self.start();
    lock(&self.state).clone()
  }

  fn restarted_elsewhere(&self) {
    *lock(&self.restarted_elsewhere) = Some((Instant::now(), self.control_file()));
    let _ = self.app.emit(CHANGED, ());
  }

  fn restart(&self) -> Restart {
    if self.state() == (NodeState::Running { external: true }) {
      return Restart::Needed;
    }
    // Stopping waits for the node to close its store, so the caller and the
    // window go on meanwhile and see the node start through `CHANGED`.
    set(&self.state, &self.app, NodeState::Starting);
    let host = self.clone();
    std::thread::spawn(move || {
      host.stop();
      host.start();
    });
    Restart::Done
  }
}

fn set(state: &Mutex<NodeState>, app: &AppHandle, new: NodeState) {
  *lock(state) = new;
  let _ = app.emit(CHANGED, ());
}

fn run_node(
  places: &Places,
  logs: &Logs,
  state: &Mutex<NodeState>,
  app: &AppHandle,
  mut stopped: oneshot::Receiver<()>,
) -> Result<(), NodeError> {
  if let Err(error) = NodeConfig::write_first(&places.config) {
    tracing::warn!(%error, "A first configuration file cannot be written");
  }
  let runtime = tokio::runtime::Builder::new_multi_thread()
    .enable_all()
    .build()?;
  runtime.block_on(async {
    // Each pass runs the node with the configuration file as it is then; a
    // command that asks for a restart ends a pass.
    let mut again = false;
    loop {
      let mut config = NodeConfig::load(&places.config)?;
      let (level, folder, keep) = config.log(&places.store)?;
      logs.follow(&level, &folder, keep);
      if let Ok(program) = std::env::current_exe() {
        config = config.with_pdf_reader(program, vec![PDF_TEXT.into()]);
      }
      let node = tokio::select! {
        node = async {
          if again {
            Node::start_again(&places.store, config).await
          } else {
            Node::start(&places.store, config).await
          }
        } => node?,
        _ = &mut stopped => return Ok(()),
      };
      set(state, app, NodeState::Running { external: false });
      let restarts = node.restart_requests();
      let mut changes = node.changes();
      let telling = async {
        while changes.changed().await.is_ok() {
          let _ = app.emit(CHANGED, ());
          // What happens meanwhile is in the next event.
          tokio::time::sleep(REST).await;
        }
        std::future::pending::<()>().await;
      };
      let mut restarting = false;
      let until = async {
        tokio::select! {
          _ = &mut stopped => {}
          () = telling => {}
          () = restarts.notified() => restarting = true,
        }
      };
      node.run_until(INTERVAL, until, |_| {}).await?;
      if !restarting {
        return Ok(());
      }
      set(state, app, NodeState::Starting);
      again = true;
    }
  })
}
