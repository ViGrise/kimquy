//! Logs of the programs that run a node.
//!
//! The crates write events with `tracing`. A program calls [`setup`] once,
//! which sends the events to the standard output stream, and [`Logs::follow`]
//! each time a node starts, which sends them to daily files as the
//! configuration of that node says. Events with the target [`TERMINAL_ONLY`]
//! stay out of the files.

mod file;

use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::{SubscriberInitExt, TryInitError};
use tracing_subscriber::{EnvFilter, Layer, Registry, fmt, reload};

use file::DailyFile;

/// Level of the logs until a configuration names one.
const FIRST_LEVEL: &str = "info";

/// Target of events that carry what gives power over a node or shows where it
/// is, such as the access token of the web interface: the person at the
/// terminal needs them, and log files are passed on to others.
pub const TERMINAL_ONLY: &str = "kimquy::terminal";

/// How each event is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Format {
  /// A line for people.
  #[default]
  Text,
  /// A JSON object on a line, for programs that collect logs.
  Json,
}

/// The logs of this program, which follow the configuration of its node.
pub struct Logs {
  level: reload::Handle<EnvFilter, Registry>,
  /// Whether the person who started the program chose the filter, which then
  /// stands above the configuration.
  chosen: bool,
  file: DailyFile,
  /// The folder and number of files followed last.
  followed: Mutex<Option<(PathBuf, usize)>>,
}

/// Sends the events of this program to the standard output stream. `filter`
/// takes the directives of `RUST_LOG`. Fails when the program has logs
/// already, or when `filter` is malformed.
pub fn setup(filter: Option<&str>, format: Format) -> Result<Logs, String> {
  let first = match filter {
    Some(filter) => EnvFilter::try_new(filter).map_err(|e| format!("log filter {filter}: {e}"))?,
    None => at_level(FIRST_LEVEL)?,
  };
  let (first, level) = reload::Layer::new(first);
  let file = DailyFile::default();
  let terminal = fmt::layer()
    .with_writer(io::stdout)
    .with_ansi(io::stdout().is_terminal());
  let daily = fmt::layer().with_writer(file.clone()).with_ansi(false);
  let (terminal, daily) = match format {
    Format::Text => (terminal.compact().boxed(), daily.compact().boxed()),
    Format::Json => (terminal.json().boxed(), daily.json().boxed()),
  };
  tracing_subscriber::registry()
    .with(first)
    .with(terminal)
    .with(daily.with_filter(filter_fn(|event| event.target() != TERMINAL_ONLY)))
    .try_init()
    .map_err(|e: TryInitError| e.to_string())?;
  Ok(Logs {
    level,
    chosen: filter.is_some(),
    file,
    followed: Mutex::default(),
  })
}

impl Logs {
  /// Writes events from `level` up from now on (`error`, `warn`, `info`,
  /// `debug` or `trace`), also to daily files in `folder`, of which the newest
  /// `keep` stay; 0 writes no files. A folder that cannot be written leaves the
  /// terminal as the only place, since a node works without its log files.
  pub fn follow(&self, level: &str, folder: &Path, keep: usize) {
    if !self.chosen {
      let changed =
        at_level(level).and_then(|level| self.level.reload(level).map_err(|e| e.to_string()));
      if let Err(error) = changed {
        tracing::warn!(%error, "The log level stays as it was");
      }
    }
    let wanted = Some((folder.to_path_buf(), keep));
    let mut followed = self.followed.lock().unwrap_or_else(|p| p.into_inner());
    if *followed == wanted {
      return;
    }
    *followed = wanted;
    let shown = folder.display();
    match self.file.open(folder, keep) {
      Ok(()) if keep > 0 => tracing::info!(folder = %shown, files = keep, "Writing log files"),
      Ok(()) => {}
      Err(error) => tracing::warn!(folder = %shown, %error, "Log files cannot be written"),
    }
  }
}

/// Events of Kimquy from `level` up, those for the terminal at every level, and
/// the errors of the libraries under it.
fn at_level(level: &str) -> Result<EnvFilter, String> {
  EnvFilter::try_new(format!("error,kimquy={level},{TERMINAL_ONLY}=info"))
    .map_err(|e| format!("log level {level}: {e}"))
}
