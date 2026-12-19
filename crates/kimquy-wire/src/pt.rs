//! Managed pluggable transports, over version 1 of the pluggable transport
//! protocol: the transport program is started with `TOR_PT_*` variables and
//! reports on standard output where it listens. A client reports a SOCKS5
//! address; a server reports the address of the bridge and the arguments
//! that clients need to reach it.

use std::net::SocketAddr;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};

use crate::WireError;

/// How long a transport may take to report its SOCKS5 address.
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(30);

/// One line a transport writes on standard output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
  /// `VERSION 1`.
  Version(String),
  /// `CMETHOD <name> socks5 <address>`.
  Method(String, SocketAddr),
  /// `SMETHOD <name> <address> [options]`, with the arguments of its
  /// `ARGS:` option.
  ServerMethod(String, SocketAddr, Vec<(String, String)>),
  /// `CMETHODS DONE` or `SMETHODS DONE`.
  Done,
  /// `VERSION-ERROR`, `ENV-ERROR`, `CMETHOD-ERROR`, `SMETHOD-ERROR` or
  /// `PROXY-ERROR`, with its text.
  Error(String),
  /// Anything else, such as `LOG` and `STATUS` lines.
  Other,
}

/// Reads one line of transport output.
pub fn parse_line(line: &str) -> Line {
  let mut words = line.split_whitespace();
  match words.next() {
    Some("VERSION") => Line::Version(words.next().unwrap_or_default().into()),
    Some("CMETHOD") => {
      let name = words.next().unwrap_or_default().to_string();
      match (words.next(), words.next().and_then(|a| a.parse().ok())) {
        (Some("socks5"), Some(addr)) => Line::Method(name, addr),
        _ => Line::Error(format!("unsupported method line: {line}")),
      }
    }
    Some("SMETHOD") => {
      let name = words.next().unwrap_or_default().to_string();
      match words.next().and_then(|a| a.parse().ok()) {
        Some(addr) => {
          let args = words.find_map(|option| option.strip_prefix("ARGS:"));
          Line::ServerMethod(name, addr, args.map(split_args).unwrap_or_default())
        }
        None => Line::Error(format!("unsupported method line: {line}")),
      }
    }
    Some("CMETHODS" | "SMETHODS") if words.next() == Some("DONE") => Line::Done,
    Some(word) if word.ends_with("-ERROR") => Line::Error(line.into()),
    _ => Line::Other,
  }
}

/// The `k=v,k=v` arguments of a server method, where a backslash escapes
/// the character after it.
fn split_args(text: &str) -> Vec<(String, String)> {
  let mut args = Vec::new();
  let (mut key, mut value) = (None, String::new());
  let mut chars = text.chars();
  loop {
    match chars.next() {
      Some('\\') => value.extend(chars.next()),
      Some('=') if key.is_none() => key = Some(std::mem::take(&mut value)),
      Some(c) if c != ',' => value.push(c),
      end => {
        if let Some(key) = key.take() {
          args.push((key, std::mem::take(&mut value)));
        }
        value.clear();
        if end.is_none() {
          return args;
        }
      }
    }
  }
}

/// A transport program. Dropping it closes the program's standard input,
/// which tells it to exit, and kills it.
struct Program {
  child: Child,
  _stdin: ChildStdin,
}

/// Starts `command` with the variables every managed transport gets and
/// `variables`, and reads its output until it says it is ready. Returns the
/// lines before that, with errors returned as such.
async fn start(
  command: &Path,
  args: &[&str],
  state: &Path,
  variables: &[(&str, String)],
) -> Result<(Program, Vec<Line>), WireError> {
  std::fs::create_dir_all(state)?;
  let mut child = Command::new(command)
    .args(args)
    .env("TOR_PT_MANAGED_TRANSPORT_VER", "1")
    .env("TOR_PT_STATE_LOCATION", state)
    .env("TOR_PT_EXIT_ON_STDIN_CLOSE", "1")
    .envs(variables.iter().map(|(name, value)| (name, value)))
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .kill_on_drop(true)
    .spawn()?;
  let stdin = child
    .stdin
    .take()
    .ok_or_else(|| WireError::Transport("no standard input".into()))?;
  let stdout = child
    .stdout
    .take()
    .ok_or_else(|| WireError::Transport("no standard output".into()))?;
  let mut lines = BufReader::new(stdout).lines();
  let read = async {
    let mut reported = Vec::new();
    while let Some(line) = lines.next_line().await? {
      match parse_line(&line) {
        Line::Version(v) if v != "1" => {
          return Err(WireError::Transport(format!("protocol version {v}")));
        }
        Line::Error(text) => return Err(WireError::Transport(text)),
        Line::Done => return Ok(reported),
        line => reported.push(line),
      }
    }
    Err(WireError::Transport(
      "the program exited before it was ready".into(),
    ))
  };
  let reported = tokio::time::timeout(LAUNCH_TIMEOUT, read)
    .await
    .map_err(|_| WireError::Transport("the program did not report in time".into()))??;
  // Later output, such as log lines, is read so the program never blocks on a full pipe.
  tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
  let program = Program {
    child,
    _stdin: stdin,
  };
  Ok((program, reported))
}

/// A running transport client. Dropping it stops the program.
pub struct ClientTransport {
  _program: Program,
  socks: SocketAddr,
}

impl ClientTransport {
  /// Starts `command` with `args` as a managed client of the transport
  /// `name`, keeping its state under `state`.
  pub async fn launch(
    command: &Path,
    args: &[&str],
    name: &str,
    state: &Path,
  ) -> Result<Self, WireError> {
    let variables = [("TOR_PT_CLIENT_TRANSPORTS", name.to_string())];
    let (program, reported) = start(command, args, state, &variables).await?;
    let socks = reported.into_iter().find_map(|line| match line {
      Line::Method(method, addr) if method == name => Some(addr),
      _ => None,
    });
    Ok(Self {
      _program: program,
      socks: socks.ok_or_else(|| WireError::Transport(format!("{name} is not offered")))?,
    })
  }

  /// The SOCKS5 address the transport listens on.
  pub fn socks(&self) -> SocketAddr {
    self.socks
  }
}

/// A running transport server, the front of a bridge: it takes disguised
/// connections and forwards what they carry to a relay. Dropping it stops
/// the program.
pub struct ServerTransport {
  program: Program,
  listening: SocketAddr,
  args: Vec<(String, String)>,
}

impl ServerTransport {
  /// Starts `command` with `args` as a managed server of the transport
  /// `name`, listening on `listen` and forwarding to the relay at `relay`.
  /// Its keys stay under `state`, so a restarted bridge keeps its address
  /// line.
  pub async fn launch(
    command: &Path,
    args: &[&str],
    name: &str,
    state: &Path,
    listen: SocketAddr,
    relay: SocketAddr,
  ) -> Result<Self, WireError> {
    let variables = [
      ("TOR_PT_SERVER_TRANSPORTS", name.to_string()),
      ("TOR_PT_SERVER_BINDADDR", format!("{name}-{listen}")),
      ("TOR_PT_ORPORT", relay.to_string()),
    ];
    let (program, reported) = start(command, args, state, &variables).await?;
    let offered = reported.into_iter().find_map(|line| match line {
      Line::ServerMethod(method, addr, args) if method == name => Some((addr, args)),
      _ => None,
    });
    let (listening, args) =
      offered.ok_or_else(|| WireError::Transport(format!("{name} is not offered")))?;
    Ok(Self {
      program,
      listening,
      args,
    })
  }

  /// The address the server listens on.
  pub fn listening(&self) -> SocketAddr {
    self.listening
  }

  /// The arguments clients need, such as the certificate of obfs4.
  pub fn args(&self) -> &[(String, String)] {
    &self.args
  }

  /// Waits until the program exits by itself.
  pub async fn exited(&mut self) -> Result<std::process::ExitStatus, WireError> {
    Ok(self.program.child.wait().await?)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn transport_output_lines_are_read() {
    assert_eq!(parse_line("VERSION 1"), Line::Version("1".into()));
    assert_eq!(
      parse_line("CMETHOD obfs4 socks5 127.0.0.1:41234"),
      Line::Method("obfs4".into(), SocketAddr::from(([127, 0, 0, 1], 41234)))
    );
    assert_eq!(parse_line("CMETHODS DONE"), Line::Done);
    assert_eq!(
      parse_line("SMETHOD obfs4 0.0.0.0:443 ARGS:cert=a\\,b\\=c+/,iat-mode=0"),
      Line::ServerMethod(
        "obfs4".into(),
        SocketAddr::from(([0, 0, 0, 0], 443)),
        vec![
          ("cert".into(), "a,b=c+/".into()),
          ("iat-mode".into(), "0".into())
        ]
      )
    );
    assert_eq!(parse_line("SMETHODS DONE"), Line::Done);
    assert!(matches!(parse_line("ENV-ERROR no state"), Line::Error(_)));
    assert!(matches!(
      parse_line("CMETHOD obfs4 socks4 127.0.0.1:1"),
      Line::Error(_)
    ));
    assert_eq!(parse_line("LOG SEVERITY=notice MESSAGE=hi"), Line::Other);
  }
}
