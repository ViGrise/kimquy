//! Source plugins: programs an operator installs, which the node runs and
//! talks to over standard input and output with one JSON object per line.
//! A range is written by the program to a file the node names, so binary
//! data never passes through JSON. See `docs/spec.md`, "Source plugins".

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::{Source, SourceError};

/// The version of the plugin protocol this node speaks.
pub const PROTOCOL_VERSION: u64 = 1;

/// The longest reply line the node reads.
const MAX_LINE: u64 = 64 * 1024;

/// How long a plugin may go without answering, or without its range file
/// growing; a plugin that stalls longer is stopped.
const STALL: Duration = Duration::from_secs(60);

/// How often the node looks at a range file while it waits for a reply.
const POLL: Duration = Duration::from_secs(1);

/// A request the node sends to a plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
  /// The first request: the protocol versions the node speaks.
  Hello,
  /// The length of the original file named by `id`.
  Length {
    /// The identifier, as the catalog record names it.
    id: String,
  },
  /// Write bytes `start..end` of the original file named by `id` to `path`.
  Read {
    /// The identifier, as the catalog record names it.
    id: String,
    /// The first byte.
    start: u64,
    /// The byte after the last.
    end: u64,
    /// The file the plugin creates and writes the bytes to.
    path: String,
  },
}

impl Request {
  /// The request as one line of JSON, without the line feed.
  pub fn encode(&self) -> String {
    let value = match self {
      Request::Hello => json!({"op": "hello", "versions": [PROTOCOL_VERSION]}),
      Request::Length { id } => json!({"id": id, "op": "length"}),
      Request::Read {
        id,
        start,
        end,
        path,
      } => json!({"end": end, "id": id, "op": "read", "path": path, "start": start}),
    };
    value.to_string()
  }
}

/// What a plugin answered to the hello request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hello {
  /// The protocol version the plugin chose.
  pub version: u64,
  /// The schemes it reads.
  pub schemes: Vec<String>,
  /// Whether it serves any range, or only whole files from their start.
  pub ranges: bool,
}

/// Reads a reply line: a JSON object, or an error the plugin reported in
/// its `error` member. Members the node does not know are ignored.
pub fn decode_reply(line: &str) -> Result<serde_json::Map<String, Value>, SourceError> {
  let Ok(Value::Object(reply)) = serde_json::from_str::<Value>(line) else {
    return Err(protocol("a reply is not a JSON object"));
  };
  if let Some(error) = reply.get("error") {
    let text = error.as_str().unwrap_or("an error without text");
    return Err(SourceError::Unavailable(format!(
      "the plugin answered: {text}"
    )));
  }
  Ok(reply)
}

/// Reads the reply to the hello request.
pub fn decode_hello(line: &str) -> Result<Hello, SourceError> {
  let reply = decode_reply(line)?;
  let version = reply
    .get("version")
    .and_then(Value::as_u64)
    .ok_or_else(|| protocol("the hello reply names no version"))?;
  if version != PROTOCOL_VERSION {
    return Err(protocol(
      "the plugin chose a protocol version the node does not speak",
    ));
  }
  let schemes = reply
    .get("schemes")
    .and_then(Value::as_array)
    .map(|list| {
      list
        .iter()
        .map(|s| s.as_str().map(String::from))
        .collect::<Option<Vec<_>>>()
    })
    .and_then(|schemes| schemes.filter(|s| !s.is_empty()))
    .ok_or_else(|| protocol("the hello reply lists no schemes"))?;
  let ranges = reply
    .get("ranges")
    .and_then(Value::as_bool)
    .ok_or_else(|| protocol("the hello reply does not say whether it serves ranges"))?;
  Ok(Hello {
    version,
    schemes,
    ranges,
  })
}

/// Reads the reply to a length request.
pub fn decode_length(line: &str) -> Result<u64, SourceError> {
  decode_reply(line)?
    .get("length")
    .and_then(Value::as_u64)
    .ok_or_else(|| protocol("the length reply names no length"))
}

/// Reads the reply to a read request.
pub fn decode_read(line: &str) -> Result<(), SourceError> {
  match decode_reply(line)?.get("ok") {
    Some(Value::Bool(true)) => Ok(()),
    _ => Err(protocol("the read reply is not ok")),
  }
}

fn protocol(message: &str) -> SourceError {
  SourceError::Unavailable(format!("plugin protocol: {message}"))
}

/// A running plugin program. A thread reads its output lines, so the node
/// can stop waiting for a plugin that stalls.
struct Process {
  child: Child,
  stdin: ChildStdin,
  lines: Receiver<io::Result<String>>,
}

impl Process {
  /// Sends `request` and waits for the reply line. While the plugin writes
  /// to `progress`, the wait lasts as long as the file keeps growing.
  fn ask(&mut self, request: &Request, progress: Option<&Path>) -> Result<String, SourceError> {
    writeln!(self.stdin, "{}", request.encode())?;
    self.stdin.flush()?;
    let (mut size, mut grew) = (0, Instant::now());
    loop {
      match self.lines.recv_timeout(POLL) {
        Ok(line) => return Ok(line?),
        Err(RecvTimeoutError::Disconnected) => {
          return Err(protocol(
            "the plugin closed its output or sent a line that is too long",
          ));
        }
        Err(RecvTimeoutError::Timeout) => {
          let now = progress
            .and_then(|p| fs::metadata(p).ok())
            .map_or(0, |m| m.len());
          if now > size {
            (size, grew) = (now, Instant::now());
          } else if grew.elapsed() > STALL {
            return Err(protocol("the plugin stalled"));
          }
        }
      }
    }
  }
}

/// Sends each line of `output` to `lines` until the output ends, an error
/// occurs or a line is longer than [`MAX_LINE`].
fn read_lines(output: impl Read, lines: mpsc::Sender<io::Result<String>>) {
  let mut output = BufReader::new(output);
  loop {
    let mut line = String::new();
    match (&mut output).take(MAX_LINE).read_line(&mut line) {
      Ok(_) if line.ends_with('\n') => {
        if lines.send(Ok(line)).is_err() {
          return;
        }
      }
      Ok(_) => return,
      Err(e) => {
        let _ = lines.send(Err(e));
        return;
      }
    }
  }
}

impl Drop for Process {
  fn drop(&mut self) {
    let _ = self.child.kill();
    let _ = self.child.wait();
  }
}

/// A source served by a plugin program. The program is started when the
/// source is created and started again after it fails; requests to one
/// program are sent one at a time.
pub struct PluginSource {
  name: String,
  command: PathBuf,
  exposes_address: bool,
  scratch: PathBuf,
  hello: Hello,
  process: Mutex<Option<Process>>,
  next_file: AtomicU64,
}

impl PluginSource {
  /// Starts the plugin `name` from `command`; ranges it returns are written
  /// to files in `scratch`. `exposes_address` is the operator's statement of
  /// whether the program shows the node's address to a third party.
  pub fn start(
    name: &str,
    command: &Path,
    exposes_address: bool,
    scratch: &Path,
  ) -> Result<Self, SourceError> {
    fs::create_dir_all(scratch)?;
    let (process, hello) = launch(command)?;
    Ok(Self {
      name: name.into(),
      command: command.into(),
      exposes_address,
      scratch: scratch.into(),
      hello,
      process: Mutex::new(Some(process)),
      next_file: AtomicU64::new(0),
    })
  }

  /// Sends `request` and returns the reply line, starting the program again
  /// if it is not running. A program that fails a request is stopped, so a
  /// confused program never answers the next request with an old reply.
  fn ask(&self, request: &Request, progress: Option<&Path>) -> Result<String, SourceError> {
    let mut slot = self
      .process
      .lock()
      .map_err(|_| SourceError::Unavailable("the plugin lock is poisoned".into()))?;
    if slot.is_none() {
      let (process, hello) = launch(&self.command)?;
      if hello != self.hello {
        return Err(protocol(
          "the plugin changed its schemes or ranges after a restart",
        ));
      }
      *slot = Some(process);
    }
    let Some(process) = slot.as_mut() else {
      return Err(protocol("the plugin is not running"));
    };
    let reply = process.ask(request, progress);
    if reply.is_err() {
      *slot = None;
    }
    reply
  }
}

fn launch(command: &Path) -> Result<(Process, Hello), SourceError> {
  let mut child = Command::new(command)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::inherit())
    .spawn()
    .map_err(|e| SourceError::Unavailable(format!("cannot start {}: {e}", command.display())))?;
  let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
    let _ = child.kill();
    return Err(protocol("the plugin's standard input or output is missing"));
  };
  let (sender, lines) = mpsc::channel();
  std::thread::spawn(move || read_lines(stdout, sender));
  let mut process = Process {
    child,
    stdin,
    lines,
  };
  let hello = decode_hello(&process.ask(&Request::Hello, None)?)?;
  Ok((process, hello))
}

impl Source for PluginSource {
  fn name(&self) -> &str {
    &self.name
  }

  fn schemes(&self) -> Vec<&str> {
    self.hello.schemes.iter().map(String::as_str).collect()
  }

  fn exposes_address(&self) -> bool {
    self.exposes_address
  }

  fn supports_ranges(&self) -> bool {
    self.hello.ranges
  }

  fn length(&self, identifier: &str) -> Result<u64, SourceError> {
    decode_length(&self.ask(
      &Request::Length {
        id: identifier.into(),
      },
      None,
    )?)
  }

  fn read(
    &self,
    identifier: &str,
    range: Range<u64>,
    out: &mut dyn Write,
  ) -> Result<(), SourceError> {
    let number = self.next_file.fetch_add(1, Ordering::Relaxed);
    let path = self.scratch.join(format!("{}-{number}.part", self.name));
    let _ = fs::remove_file(&path);
    let result = self.read_through(identifier, range, &path, out);
    let _ = fs::remove_file(&path);
    result
  }
}

impl PluginSource {
  fn read_through(
    &self,
    identifier: &str,
    range: Range<u64>,
    path: &Path,
    out: &mut dyn Write,
  ) -> Result<(), SourceError> {
    decode_read(
      &self.ask(
        &Request::Read {
          id: identifier.into(),
          start: range.start,
          end: range.end,
          path: path
            .to_str()
            .ok_or_else(|| protocol("the scratch folder's path is not UTF-8"))?
            .into(),
        },
        Some(path),
      )?,
    )?;
    let wanted = range.end - range.start;
    let mut file = File::open(path)?;
    if file.metadata()?.len() != wanted {
      return Err(protocol(
        "the plugin wrote a different number of bytes than asked",
      ));
    }
    if io::copy(&mut file, out)? != wanted {
      return Err(protocol("the plugin's file changed while it was read"));
    }
    Ok(())
  }
}
