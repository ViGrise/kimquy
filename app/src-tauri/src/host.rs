//! The node behind the window: one the app runs, or one that runs already.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use kimquy_api::{Host, NodeState, Places, Restart};
use kimquy_node::{ControlClient, Node, NodeConfig, NodeError};
use tauri::{AppHandle, Emitter};
use tokio::sync::oneshot;

use crate::PDF_TEXT;

/// Event the page gets when the node's state changes or a round of upkeep
/// ends.
const CHANGED: &str = "node-changed";

/// Time between two rounds of upkeep. Changes run a round at once.
const INTERVAL: Duration = Duration::from_secs(600);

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

/// Runs the app's node, or finds the one that runs already. Clones share
/// one node.
#[derive(Clone)]
pub struct NodeHost {
  places: Places,
  app: AppHandle,
  state: Arc<Mutex<NodeState>>,
  running: Arc<Mutex<Option<Running>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
  mutex
    .lock()
    .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl NodeHost {
  /// A host that runs nothing yet.
  pub fn new(places: Places, app: AppHandle) -> Self {
    Self {
      places,
      app,
      state: Arc::new(Mutex::new(NodeState::Starting)),
      running: Arc::default(),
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
    let (places, state, app) = (
      self.places.clone(),
      Arc::clone(&self.state),
      self.app.clone(),
    );
    let thread = std::thread::spawn(move || {
      if let Err(e) = run_node(&places, &state, &app, stopped) {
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
    if state == (NodeState::Running { external: true })
      && matches!(ControlClient::connect(&self.places.store), Ok(None))
    {
      // The program that ran the node ended, so the app runs one.
      self.start();
      return lock(&self.state).clone();
    }
    state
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
  state: &Mutex<NodeState>,
  app: &AppHandle,
  mut stopped: oneshot::Receiver<()>,
) -> Result<(), NodeError> {
  let mut config = NodeConfig::load(&places.config)?;
  if let Ok(program) = std::env::current_exe() {
    config = config.with_pdf_reader(program, vec![PDF_TEXT.into()]);
  }
  let runtime = tokio::runtime::Builder::new_multi_thread()
    .enable_all()
    .build()?;
  runtime.block_on(async {
    let node = tokio::select! {
      node = Node::start(&places.store, config) => node?,
      _ = &mut stopped => return Ok(()),
    };
    set(state, app, NodeState::Running { external: false });
    let stop = async {
      let _ = stopped.await;
    };
    node
      .run_until(INTERVAL, stop, |_| {
        let _ = app.emit(CHANGED, ());
      })
      .await
  })
}
