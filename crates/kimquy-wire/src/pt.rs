//! Managed pluggable transport clients, over version 1 of the pluggable
//! transport protocol: the node starts the program with `TOR_PT_*`
//! variables and reads the SOCKS5 address it reports on standard output.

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
  /// `CMETHODS DONE`.
  Done,
  /// `VERSION-ERROR`, `ENV-ERROR`, `CMETHOD-ERROR` or `PROXY-ERROR`, with its text.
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
    Some("CMETHODS") if words.next() == Some("DONE") => Line::Done,
    Some(word) if word.ends_with("-ERROR") => Line::Error(line.into()),
    _ => Line::Other,
  }
}

/// A running transport client. Dropping it closes the program's standard
/// input, which tells it to exit, and kills it.
pub struct ClientTransport {
  _child: Child,
  _stdin: ChildStdin,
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
    std::fs::create_dir_all(state)?;
    let mut child = Command::new(command)
      .args(args)
      .env("TOR_PT_MANAGED_TRANSPORT_VER", "1")
      .env("TOR_PT_STATE_LOCATION", state)
      .env("TOR_PT_EXIT_ON_STDIN_CLOSE", "1")
      .env("TOR_PT_CLIENT_TRANSPORTS", name)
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
      let mut socks = None;
      while let Some(line) = lines.next_line().await? {
        match parse_line(&line) {
          Line::Version(v) if v != "1" => {
            return Err(WireError::Transport(format!("protocol version {v}")));
          }
          Line::Method(method, addr) if method == name => socks = Some(addr),
          Line::Error(text) => return Err(WireError::Transport(text)),
          Line::Done => {
            return socks.ok_or_else(|| WireError::Transport(format!("{name} is not offered")));
          }
          _ => {}
        }
      }
      Err(WireError::Transport(
        "the program exited before it was ready".into(),
      ))
    };
    let socks = tokio::time::timeout(LAUNCH_TIMEOUT, read)
      .await
      .map_err(|_| WireError::Transport("the program did not report in time".into()))??;
    // Later output, such as log lines, is read so the program never blocks on a full pipe.
    tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
    Ok(Self {
      _child: child,
      _stdin: stdin,
      socks,
    })
  }

  /// The SOCKS5 address the transport listens on.
  pub fn socks(&self) -> SocketAddr {
    self.socks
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
    assert!(matches!(parse_line("ENV-ERROR no state"), Line::Error(_)));
    assert!(matches!(
      parse_line("CMETHOD obfs4 socks4 127.0.0.1:1"),
      Line::Error(_)
    ));
    assert_eq!(parse_line("LOG SEVERITY=notice MESSAGE=hi"), Line::Other);
  }
}
