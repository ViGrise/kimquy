//! Command dispatch and the helpers the commands share.

mod args;
mod bridge;
mod catalog;
mod config;
mod folder;
mod follow;
mod get;
mod import;
mod lists;
mod mount;
mod pin;
mod publish;
mod relay;
mod run;
mod search;
mod store;
mod updates;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kimquy_node::{Commands, ControlClient, NodeConfig, NodeError, Reply, Request};

pub use args::Cli;
use args::{Command, LogArgs, LogFormat};
use kimquy_telemetry::{Format, Logs};

/// How long a command waits for a node that is starting or stopping.
const NODE_WAIT: Duration = Duration::from_secs(20);

/// Runs the command the arguments name.
pub fn run(cli: Cli) -> Result<(), String> {
  let store = cli
    .store
    .unwrap_or_else(|| home_path("KIMQUY_STORE", "store"));
  let config_path = cli
    .config
    .unwrap_or_else(|| home_path("KIMQUY_CONFIG", "kimquy.toml"));
  match cli.command {
    Command::Run { interval, log } => run::run(&store, &config_path, interval, &log),
    Command::Search(args) => search::search(&store, args),
    Command::Config { command } => config::config(&config_path, command),
    Command::Folder { command } => folder::folder(&store, &config_path, command),
    Command::Store { command } => store::store(&store, &config_path, command),
    Command::Pin { catalog, none } => pin::pin(&store, &config_path, catalog, none),
    Command::Catalog { command } => catalog::catalog(&store, &config_path, command),
    Command::Signer { command } => lists::signer(&store, &config_path, command),
    Command::Directory { command } => lists::directory(&store, &config_path, command),
    Command::Blocklist { command } => lists::blocklist(&store, &config_path, command),
    Command::Publish(args) => publish::publish(&store, &config_path, args),
    Command::Unpublish {
      content_id,
      catalog,
      reason,
      note,
    } => publish::unpublish(&store, &config_path, content_id, catalog, reason, note),
    Command::Get { content_id, out } => get::get(&store, &config_path, content_id, out),
    Command::PdfText { file, out } => {
      kimquy_search::write_pdf_text(&file, &out).map_err(|e| e.to_string())
    }
    Command::Bridge(args) => bridge::bridge(&store, args),
    Command::Relay(args) => relay::relay(args),
    Command::Mount { folder } => mount::mount(&store, &config_path, folder),
    Command::Unmount { folder } => mount::unmount(&store, &config_path, folder),
    Command::Import { folder } => import::import(&store, &config_path, folder),
  }
}

/// Sends the events of a program that keeps running to the standard error
/// stream.
fn logs(args: &LogArgs) -> Result<Logs, String> {
  let format = match args.log_format {
    LogFormat::Text => Format::Text,
    LogFormat::Json => Format::Json,
  };
  let filter = args
    .log_level
    .as_deref()
    .filter(|filter| !filter.is_empty());
  kimquy_telemetry::setup(filter, format)
}

fn home_path(variable: &str, default: &str) -> PathBuf {
  if let Some(path) = std::env::var_os(variable) {
    return PathBuf::from(path);
  }
  let home = std::env::var_os("HOME")
    .or_else(|| std::env::var_os("USERPROFILE"))
    .unwrap_or_default();
  PathBuf::from(home).join("kimquy").join(default)
}

fn load_config(path: &Path) -> Result<NodeConfig, String> {
  NodeConfig::load(path).map_err(error)
}

/// Applies a change through the node running on the store folder, or
/// directly to the store when no node runs there. A node that is starting
/// or stopping is waited for.
fn change(folder: &Path, config: &Path, request: Request) -> Result<Reply, String> {
  let latest = Instant::now() + NODE_WAIT;
  loop {
    if let Some(node) = ControlClient::connect(folder).map_err(error)? {
      return node.send(&request).map_err(error);
    }
    match Commands::open(folder, load_config(config)?) {
      Ok(commands) => return commands.apply(request).map_err(error),
      Err(NodeError::StoreInUse) if Instant::now() < latest => {
        std::thread::sleep(Duration::from_millis(100));
      }
      Err(e) => return Err(error(e)),
    }
  }
}

/// Has a node that runs on `folder` read the configuration file `config`
/// again, and tells when the change takes effect.
fn reload(folder: &Path, config: &Path) -> Result<String, String> {
  let Some(node) = ControlClient::connect(folder).map_err(error)? else {
    return Ok("the node reads it as it starts".into());
  };
  let request = Request::Reload {
    config: absolute(config)?,
  };
  match node.send(&request).map_err(error)? {
    Reply::Reloaded(restart) if restart.is_empty() => Ok("the running node uses it now".into()),
    Reply::Reloaded(restart) => Ok(format!(
      "the running node uses it now, and {} after a restart",
      restart.join(", ")
    )),
    _ => Err("the node sent an unexpected answer".into()),
  }
}

/// The node reads and writes request paths from its own working folder.
fn absolute(path: &Path) -> Result<PathBuf, String> {
  std::path::absolute(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Completes when the program is asked to stop, and logs that it was.
/// Listening starts with the call, so a signal that comes before the first
/// wait counts.
fn stop_requested() -> impl Future<Output = ()> {
  let signal = stop_signal();
  async move {
    let signal = signal.await;
    tracing::info!(signal, "Shutdown signal received");
  }
}

/// Completes with the name of the signal: Ctrl-C, or on Unix the SIGTERM that
/// service managers send.
#[cfg(unix)]
fn stop_signal() -> impl Future<Output = &'static str> {
  use tokio::signal::unix::{SignalKind, signal};

  let signals = [SignalKind::interrupt(), SignalKind::terminate()].map(signal);
  async move {
    match signals {
      [Ok(mut interrupted), Ok(mut terminated)] => {
        tokio::select! {
          _ = interrupted.recv() => "SIGINT",
          _ = terminated.recv() => "SIGTERM",
        }
      }
      _ => {
        let _ = tokio::signal::ctrl_c().await;
        "SIGINT"
      }
    }
  }
}

/// Completes when the program is asked to stop with Ctrl-C.
#[cfg(not(unix))]
async fn stop_signal() -> &'static str {
  let _ = tokio::signal::ctrl_c().await;
  "Ctrl-C"
}

fn error(e: kimquy_node::NodeError) -> String {
  e.to_string()
}

fn hex(bytes: &[u8]) -> String {
  bytes.iter().map(|b| format!("{b:02x}")).collect()
}
