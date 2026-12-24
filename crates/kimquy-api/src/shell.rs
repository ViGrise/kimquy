//! A shell of this machine in a pseudo-terminal, as a terminal window or an
//! SSH server runs one: under the account of the node, in a session of its
//! own, which ends whole.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use axum::body::Bytes;
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use tokio::sync::{Notify, mpsc, oneshot};

use crate::Places;

/// Bytes of output that wait for the browser. When that many do, the program
/// that writes waits, as it does for a slow terminal.
const MOST_OUTPUT: usize = 64 << 10;
/// Most messages of the browser that wait for the shell.
const MOST_KEYS: usize = 16;

/// How many letters fit in the window of the terminal.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub(crate) struct Size {
  columns: u16,
  rows: u16,
}

impl Size {
  fn of_pty(self) -> PtySize {
    PtySize {
      rows: self.rows.max(1),
      cols: self.columns.max(1),
      ..PtySize::default()
    }
  }
}

/// A shell that runs. Dropping it ends it, with everything it started that
/// did not leave its session.
pub(crate) struct Shell {
  /// The program.
  pub name: String,
  leader: Option<u32>,
  ended: bool,
  master: Mutex<Box<dyn MasterPty + Send>>,
  // The pseudo-terminal types a line end as the last sender goes, which would
  // run a command that was typed half. The shell is gone by then, since fields
  // go after `drop` ran.
  input: mpsc::Sender<Bytes>,
}

/// What a shell tells.
pub(crate) struct Told {
  /// What its programs write.
  pub output: Output,
  /// The exit code, once the shell exits.
  pub code: oneshot::Receiver<Option<u32>>,
}

#[derive(Default)]
struct Gathered {
  bytes: Vec<u8>,
  /// Whether no more is written.
  ended: bool,
  /// Whether nobody takes it any more.
  unwanted: bool,
}

/// What the programs of a shell write, gathered until it is taken. A read of a
/// pseudo-terminal may give no more than a few letters.
#[derive(Default)]
struct Gathering {
  now: Mutex<Gathered>,
  more: Notify,
  taken: Condvar,
}

impl Gathering {
  fn now(&self) -> MutexGuard<'_, Gathered> {
    self.now.lock().unwrap_or_else(PoisonError::into_inner)
  }

  /// Adds `piece`, once there is room for it.
  fn add(&self, piece: &[u8]) {
    let is_full = |now: &mut Gathered| now.bytes.len() + piece.len() > MOST_OUTPUT && !now.unwanted;
    let now = self.taken.wait_while(self.now(), is_full);
    let mut now = now.unwrap_or_else(PoisonError::into_inner);
    // What comes after the browser left is dropped, since Windows ends no
    // shell whose output waits.
    if !now.unwanted {
      now.bytes.extend_from_slice(piece);
      drop(now);
      self.more.notify_one();
    }
  }

  fn end(&self) {
    self.now().ended = true;
    self.more.notify_one();
  }
}

/// The end of the output that a browser takes.
pub(crate) struct Output(Arc<Gathering>);

impl Output {
  /// All that was written since the last time, once there is some; `None`
  /// when no program is left to write.
  pub async fn take(&mut self) -> Option<Vec<u8>> {
    loop {
      {
        let mut now = self.0.now();
        if !now.bytes.is_empty() {
          self.0.taken.notify_one();
          return Some(std::mem::take(&mut now.bytes));
        }
        if now.ended {
          return None;
        }
      }
      self.0.more.notified().await;
    }
  }
}

impl Drop for Output {
  fn drop(&mut self) {
    self.0.now().unwanted = true;
    self.0.taken.notify_one();
  }
}

impl Shell {
  /// Starts a shell. The commands of `kimquy` in it find the node at `places`.
  /// It blocks until the program runs.
  pub fn start(size: Size, places: &Places) -> Result<(Self, Told), String> {
    let (mut command, name) = program();
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    command.env("KIMQUY_STORE", &places.store);
    command.env("KIMQUY_CONFIG", &places.config);
    if ["LC_ALL", "LC_CTYPE", "LANG"]
      .iter()
      .all(|name| command.get_env(name).is_none())
    {
      // Services start without a language, and shells then take each byte of a
      // letter such as "ế" for a letter of its own.
      let letters = if cfg!(target_os = "macos") {
        "UTF-8"
      } else {
        "C.UTF-8"
      };
      command.env("LC_CTYPE", letters);
    }
    command.cwd(folder(&places.store));

    let pty = native_pty_system().openpty(size.of_pty()).map_err(failed)?;
    let mut reader = pty.master.try_clone_reader().map_err(failed)?;
    let mut writer = pty.master.take_writer().map_err(failed)?;
    let mut child = pty.slave.spawn_command(command).map_err(failed)?;
    // The output ends once the programs of the shell alone held this end.
    drop(pty.slave);

    let (input, mut typed) = mpsc::channel::<Bytes>(MOST_KEYS);
    let shell = Self {
      name,
      leader: child.process_id(),
      ended: false,
      master: Mutex::new(pty.master),
      input,
    };
    let gathering = Arc::new(Gathering::default());
    let output = Output(Arc::clone(&gathering));
    let (exited, code) = oneshot::channel();
    let thread = |name: &str| thread::Builder::new().name(format!("terminal {name}"));
    thread("exit")
      .spawn(move || {
        let code = child.wait().ok().map(|status| status.exit_code());
        let _ = exited.send(code);
      })
      .map_err(failed)?;
    thread("output")
      .spawn(move || {
        let mut piece = vec![0; MOST_OUTPUT / 4];
        while let Ok(read @ 1..) = reader.read(&mut piece) {
          gathering.add(&piece[..read]);
        }
        gathering.end();
      })
      .map_err(failed)?;
    thread("input")
      .spawn(move || {
        while let Some(keys) = typed.blocking_recv() {
          if writer
            .write_all(&keys)
            .and_then(|()| writer.flush())
            .is_err()
          {
            break;
          }
        }
      })
      .map_err(failed)?;
    Ok((shell, Told { output, code }))
  }

  /// Types `keys`. It waits while the shell takes no more.
  pub async fn write(&self, keys: Bytes) {
    // A shell that exits takes nothing any more, and its exit is told.
    let _ = self.input.send(keys).await;
  }

  /// Tells the programs in the terminal its new size.
  pub fn resize(&self, size: Size) {
    let master = self.master.lock().unwrap_or_else(PoisonError::into_inner);
    let _ = master.resize(size.of_pty());
  }

  /// Ends the shell and what it started, which get a moment to save their
  /// work. It blocks that long.
  pub fn end(&mut self) {
    self.ended = true;
    if let Some(leader) = self.leader {
      session::hang_up(leader);
      session::wait(leader);
      session::kill(leader);
    }
  }
}

impl Drop for Shell {
  fn drop(&mut self) {
    if let Some(leader) = self.leader.filter(|_| !self.ended) {
      session::hang_up(leader);
      session::kill(leader);
    }
  }
}

fn failed(why: impl std::fmt::Display) -> String {
  format!("no shell could be started: {why}")
}

/// The folder a shell starts in: the home folder, or the store of an account
/// without one.
fn folder(store: &Path) -> PathBuf {
  std::env::home_dir()
    .filter(|home| home.is_dir())
    .unwrap_or_else(|| store.to_path_buf())
}

/// The shell of the account, as a login shell. Accounts of services have one
/// that lets nobody in; they get a plain one.
#[cfg(unix)]
fn program() -> (CommandBuilder, String) {
  // It has $SHELL, or else the shell in the account's entry.
  let mut command = CommandBuilder::new_default_prog();
  let own = command.get_env("SHELL").map(PathBuf::from);
  let shell = usable_shell(own);
  let name = shell.to_string_lossy().into_owned();
  command.env("SHELL", &shell);
  (command, name)
}

#[cfg(unix)]
fn usable_shell(own: Option<PathBuf>) -> PathBuf {
  use std::os::unix::fs::PermissionsExt;
  let runs = |shell: &PathBuf| {
    let name = shell.file_name().and_then(|name| name.to_str());
    let lets_in = !matches!(name, None | Some("nologin" | "false" | "true" | "sync"));
    let file = std::fs::metadata(shell);
    lets_in && file.is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
  };
  own
    .into_iter()
    .chain(["/bin/bash".into(), "/usr/bin/bash".into()])
    .find(runs)
    .unwrap_or_else(|| "/bin/sh".into())
}

#[cfg(windows)]
fn program() -> (CommandBuilder, String) {
  let powershell = std::env::var_os("SystemRoot")
    .map(|root| PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
    .filter(|program| program.is_file());
  match powershell {
    Some(program) => (
      CommandBuilder::new(&program),
      program.to_string_lossy().into_owned(),
    ),
    None => (CommandBuilder::new_default_prog(), "cmd.exe".into()),
  }
}

/// The session of a shell: the shell and its jobs, each of which is a process
/// group of its own. A program that begins a session itself, such as `tmux`,
/// has left it.
#[cfg(unix)]
mod session {
  use std::time::{Duration, Instant};

  use rustix::process::{Pid, Signal, kill_process, kill_process_group};

  /// How long programs have to end by themselves.
  const PATIENCE: Duration = Duration::from_millis(1500);
  const LOOK_AGAIN: Duration = Duration::from_millis(50);

  fn pid(id: u32) -> Option<Pid> {
    Pid::from_raw(i32::try_from(id).ok()?)
  }

  /// The processes of the session. The system's own processes have session 0,
  /// which `getsid` of `rustix` cannot tell.
  #[cfg(target_os = "linux")]
  fn members(leader: Pid) -> Vec<Pid> {
    let entries = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    let member = |entry: std::fs::DirEntry| {
      let id = entry.file_name().to_str()?.parse().ok()?;
      let stat = std::fs::read(entry.path().join("stat")).ok()?;
      let stat = String::from_utf8_lossy(&stat);
      // The name of the program, in brackets, may hold spaces and brackets.
      // The state, the parent, the group and the session follow it.
      let (_, fields) = stat.rsplit_once(')')?;
      let session: i32 = fields.split_whitespace().nth(3)?.parse().ok()?;
      (session == leader.as_raw_pid()).then(|| pid(id))?
    };
    entries.filter_map(member).collect()
  }

  #[cfg(not(target_os = "linux"))]
  fn members(leader: Pid) -> Vec<Pid> {
    let listed = std::process::Command::new("/bin/ps")
      .args(["-A", "-o", "pid="])
      .output();
    let listed = listed.map(|out| out.stdout).unwrap_or_default();
    let listed = String::from_utf8_lossy(&listed);
    let ids = listed.split_whitespace().filter_map(|id| id.parse().ok());
    let mut all: Vec<Pid> = ids.filter_map(pid).collect();
    all.retain(|one| rustix::process::getsid(Some(*one)).is_ok_and(|session| session == leader));
    all
  }

  fn signal(leader: u32, signals: &[Signal]) {
    let Some(leader) = pid(leader) else {
      return;
    };
    let members = members(leader);
    for signal in signals {
      // The group of the shell is there even when the system lists nothing.
      let _ = kill_process_group(leader, *signal);
      for member in &members {
        let _ = kill_process(*member, *signal);
      }
    }
  }

  /// Tells every program that its terminal is gone. A stopped one goes on, so
  /// that it learns of it.
  pub fn hang_up(leader: u32) {
    signal(leader, &[Signal::HUP, Signal::CONT]);
  }

  /// Waits until all ended, or for as long as they may take.
  pub fn wait(leader: u32) {
    let latest = Instant::now() + PATIENCE;
    while Instant::now() < latest && pid(leader).is_some_and(|leader| !members(leader).is_empty()) {
      std::thread::sleep(LOOK_AGAIN);
    }
  }

  pub fn kill(leader: u32) {
    signal(leader, &[Signal::KILL]);
  }
}

/// Closing the pseudo-console, as the shell is dropped, ends the programs in
/// it.
#[cfg(windows)]
mod session {
  pub fn hang_up(_: u32) {}
  pub fn wait(_: u32) {}
  pub fn kill(_: u32) {}
}

#[cfg(all(test, unix))]
mod tests {
  use super::usable_shell;

  #[test]
  fn accounts_that_let_nobody_in_get_a_plain_shell() {
    for own in ["/usr/sbin/nologin", "/bin/false", "/not/there", "/tmp"] {
      let shell = usable_shell(Some(own.into()));
      assert!(shell.ends_with("bash") || shell.ends_with("sh"), "{own}");
    }
    let own = usable_shell(Some("/bin/sh".into()));
    assert_eq!(own, std::path::Path::new("/bin/sh"));
  }
}
