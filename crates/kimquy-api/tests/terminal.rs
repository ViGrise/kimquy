//! Shells over the web interface: who gets one, who may turn them on, and
//! what is left when one ends.

#![cfg(all(feature = "http", unix))]

use std::error::Error;
use std::fs;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use kimquy_api::{Api, Call, Host, NodeState, Places, Restart, http};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use tokio_tungstenite::{WebSocketStream, client_async};

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

const PATIENCE: Duration = Duration::from_secs(20);
const ON: &str = "[web]\nterminal = true\n";

struct Idle;

impl Host for Idle {
  fn state(&self) -> NodeState {
    NodeState::Starting
  }

  fn restart(&self) -> Restart {
    Restart::Needed
  }
}

/// A web interface without a node.
struct Interface {
  work: tempfile::TempDir,
  api: Api,
  address: SocketAddr,
  token: String,
  session: String,
  stop: oneshot::Sender<()>,
  serving: JoinHandle<std::io::Result<()>>,
}

impl Interface {
  async fn serve(config: &str) -> TestResult<Self> {
    let work = tempfile::tempdir()?;
    let places = Places {
      store: work.path().join("store"),
      config: work.path().join("kimquy.toml"),
    };
    fs::create_dir(&places.store)?;
    fs::write(&places.config, config)?;
    let token = http::access_token(&places.store)?;
    let api = Api::new(places, Arc::new(Idle));
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let (stop, stopped) = oneshot::channel();
    let site = http::router(api.clone(), &token, None);
    let serving = tokio::spawn(http::serve(listener, site, async {
      let _ = stopped.await;
    }));
    let mut interface = Self {
      work,
      api,
      address,
      token: token.clone(),
      session: String::new(),
      stop,
      serving,
    };
    let (_, cookie, _) = interface.post("session", json!({ "token": token })).await?;
    interface.session = cookie;
    Ok(interface)
  }

  fn config(&self) -> PathBuf {
    self.work.path().join("kimquy.toml")
  }

  async fn post(&self, to: &str, body: Value) -> TestResult<(u16, String, Value)> {
    let url = format!("http://{}/api/{to}", self.address);
    let session = self.session.clone();
    let sent = tokio::task::spawn_blocking(move || {
      let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
      let mut answer = agent
        .post(url)
        .header("Content-Type", "application/json")
        .header("Cookie", session)
        .send(body.to_string())
        .map_err(|e| e.to_string())?;
      let cookie = answer.headers().get("set-cookie");
      let cookie = cookie.and_then(|c| c.to_str().ok()?.split(';').next());
      let cookie = cookie.unwrap_or_default().to_string();
      let body = answer.body_mut().read_to_string();
      Ok::<_, String>((answer.status().as_u16(), cookie, body.unwrap_or_default()))
    });
    let (status, cookie, body) = sent.await??;
    Ok((
      status,
      cookie,
      serde_json::from_str(&body).unwrap_or_default(),
    ))
  }

  async fn call(&self, method: &str, params: Value) -> TestResult<(u16, Value)> {
    let call = json!({ "method": method, "params": params });
    let (status, _, answer) = self.post("call", call).await?;
    Ok((status, answer))
  }

  /// Opens a socket as a page of `origin` does, or answers the status that
  /// refused it.
  async fn socket(&self, origin: Option<&str>, session: &str) -> TestResult<Result<Browser, u16>> {
    let mut request = format!("ws://{}/api/terminal", self.address).into_client_request()?;
    if let Some(origin) = origin {
      request.headers_mut().insert("Origin", origin.parse()?);
    }
    request.headers_mut().insert("Cookie", session.parse()?);
    let stream = TcpStream::connect(self.address).await?;
    match client_async(request, stream).await {
      Ok((socket, _)) => Ok(Ok(Browser {
        socket,
        seen: String::new(),
      })),
      Err(WsError::Http(answer)) => Ok(Err(answer.status().as_u16())),
      Err(e) => Err(e.into()),
    }
  }

  async fn browser(&self) -> TestResult<Browser> {
    let origin = format!("http://{}", self.address);
    let socket = self.socket(Some(&origin), &self.session).await?;
    socket.map_err(|status| format!("refused with {status}").into())
  }

  /// Opens a terminal with `token` and returns the first answer.
  async fn begin(&self, token: &str) -> TestResult<(Browser, Value)> {
    let mut browser = self.browser().await?;
    let first = json!({ "token": token, "columns": 80, "rows": 24 });
    browser.say(&first).await?;
    let answer = browser.told().await?;
    Ok((browser, answer))
  }

  async fn shell(&self) -> TestResult<Browser> {
    let (browser, answer) = self.begin(&self.token).await?;
    if answer["started"]["shell"].is_string() {
      Ok(browser)
    } else {
      Err(answer.to_string().into())
    }
  }
}

struct Browser {
  socket: WebSocketStream<TcpStream>,
  /// What the shell wrote.
  seen: String,
}

impl Browser {
  async fn say(&mut self, words: &Value) -> TestResult {
    let words = Message::Text(words.to_string().into());
    Ok(self.socket.send(words).await?)
  }

  async fn keys(&mut self, keys: &str) -> TestResult {
    let keys = Message::Binary(keys.as_bytes().to_vec().into());
    Ok(self.socket.send(keys).await?)
  }

  /// Tells that the page showed `bytes` more. The shell may be gone by then.
  async fn showed(&mut self, bytes: usize) {
    let _ = self.say(&json!({ "shown": bytes })).await;
  }

  /// Reads what comes until nothing does for a while, and shows none of it.
  async fn unshown(&mut self) -> usize {
    let mut bytes = 0;
    while let Ok(Some(Ok(message))) = timeout(Duration::from_secs(1), self.socket.next()).await {
      bytes += message.len();
    }
    bytes
  }

  /// The next message in words, past what the shell writes; null once the
  /// socket closed.
  async fn told(&mut self) -> TestResult<Value> {
    timeout(PATIENCE, async {
      loop {
        match self.socket.next().await {
          Some(Ok(Message::Text(words))) => return Ok(serde_json::from_str(&words)?),
          Some(Ok(Message::Binary(piece))) => {
            self.seen.push_str(&String::from_utf8_lossy(&piece));
            self.showed(piece.len()).await;
          }
          Some(Ok(_)) => {}
          None => return Ok(Value::Null),
          Some(Err(e)) => return Err(e.into()),
        }
      }
    })
    .await
    .map_err(|_| format!("nothing was said after {:?}", self.seen))?
  }

  /// Runs `command`, and tells how many bytes and messages came until its end.
  async fn output_of(&mut self, command: &str) -> TestResult<(usize, usize)> {
    self.keys(&format!("{command}; echo e'n'd\n")).await?;
    let (mut bytes, mut messages) = (0, 0);
    let mut last = Vec::new();
    timeout(PATIENCE, async {
      while !last.windows(3).any(|word| word == b"end") {
        if let Some(Ok(Message::Binary(piece))) = self.socket.next().await {
          self.showed(piece.len()).await;
          bytes += piece.len();
          messages += 1;
          // The word may come in two pieces.
          last.drain(..last.len().saturating_sub(2));
          last.extend_from_slice(&piece);
        }
      }
    })
    .await?;
    Ok((bytes, messages))
  }

  /// The number in `variable` of the shell, such as the id of a process.
  async fn number(&mut self, variable: &str) -> TestResult<String> {
    // The quotes tell what is typed from what it writes. Shells of some systems
    // write notes for the terminal, with names such as `machineid=`.
    self.keys(&format!("echo 'n'umber-is={variable}\n")).await?;
    self.line_after("number-is=").await
  }

  /// Waits until the shell wrote `start`, and returns what follows it up to
  /// the end of the line.
  async fn line_after(&mut self, start: &str) -> TestResult<String> {
    let found = |seen: &str| {
      let (_, rest) = seen.split_once(start)?;
      let (line, _) = rest.split_once('\r')?;
      Some(line.to_string())
    };
    timeout(PATIENCE, async {
      loop {
        if let Some(line) = found(&self.seen) {
          self.seen.clear();
          return Ok(line);
        }
        match self.socket.next().await {
          Some(Ok(Message::Binary(piece))) => {
            self.seen.push_str(&String::from_utf8_lossy(&piece));
            self.showed(piece.len()).await;
          }
          Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
          other => return Err(format!("{other:?} after {:?}", self.seen).into()),
        }
      }
    })
    .await
    .map_err(|_| format!("no {start} in {:?}", self.seen))?
  }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_needs_the_session_the_own_page_the_token_and_the_option() -> TestResult {
  let web = Interface::serve("").await?;
  let own = format!("http://{}", web.address);
  let refused = async |origin: Option<&str>, session: &str| -> TestResult<Option<u16>> {
    Ok(web.socket(origin, session).await?.err())
  };
  assert_eq!(refused(Some(&own), "").await?, Some(401));
  for origin in [None, Some("https://example.org"), Some("null")] {
    assert_eq!(
      refused(origin, &web.session).await?,
      Some(403),
      "{origin:?}"
    );
  }

  let reason = async |token: &str| -> TestResult<Value> {
    let (mut browser, answer) = web.begin(token).await?;
    assert_eq!(browser.told().await?, Value::Null, "the socket closes");
    Ok(answer["reason"].clone())
  };
  assert_eq!(reason(&web.token).await?, "disabled");
  // The option counts as the file has it when a terminal opens.
  fs::write(web.config(), ON)?;
  assert_eq!(reason(&"0".repeat(64)).await?, "token");
  let cookie = web.session.split_once('=').ok_or("no cookie")?.1;
  assert_eq!(
    reason(cookie).await?,
    "token",
    "the session is not the token"
  );
  let (_, state) = web.call("terminal", Value::Null).await?;
  assert_eq!(state, json!({ "enabled": true, "config": web.config() }));
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_web_interface_cannot_turn_terminals_on_or_off() -> TestResult {
  let keep = "[log]\nkeep = 3\n";
  let web = Interface::serve(keep).await?;
  let on = json!({ "options": { "web.terminal": true } });
  let (status, answer) = web.call("setOptions", on.clone()).await?;
  assert_eq!(status, 422);
  let why = answer["error"].as_str().unwrap_or_default();
  assert!(why.contains("web.terminal is changed on the node's machine"));
  let (_, checked) = web.call("checkOptions", on.clone()).await?;
  assert_eq!(checked["ok"], false);
  let ways = [
    "[web]\nterminal = true\n",
    "web.terminal = true\n",
    "web = { terminal = true }\n",
    "[\"web\"]\n\"termin\\u0061l\" = true\n",
  ];
  for text in ways {
    let text = json!({ "text": text });
    let (status, answer) = web.call("writeConfig", text.clone()).await?;
    assert_eq!(status, 422, "{text}");
    assert!(
      answer["error"]
        .as_str()
        .is_some_and(|why| why.contains("web.terminal"))
    );
    assert_eq!(web.call("checkConfig", text).await?.1["ok"], false);
  }
  assert_eq!(fs::read_to_string(web.config())?, keep);

  // What a person wrote on the machine stays as it is, beside other changes.
  fs::write(web.config(), ON)?;
  let off = json!({ "options": { "web.terminal": null } });
  assert_eq!(web.call("setOptions", off).await?.0, 422);
  assert_eq!(
    web.call("writeConfig", json!({ "text": keep })).await?.0,
    422
  );
  let other = json!({ "options": { "log.keep": 5 } });
  assert_eq!(web.call("setOptions", other).await?.0, 200);
  let text = format!("{keep}{ON}");
  assert_eq!(
    web.call("writeConfig", json!({ "text": text })).await?.0,
    200
  );

  let (_, options) = web.call("options", json!({})).await?;
  let named = |name: &str| {
    let options = options.as_array().into_iter().flatten();
    options.clone().find(|option| option["name"] == name)
  };
  let terminal = named("web.terminal").ok_or("not shown")?;
  assert_eq!(terminal["onMachine"], true);
  assert!(terminal["blocked"].is_string());
  assert_eq!(named("log.keep").ok_or("not shown")?["onMachine"], false);

  // The desktop app runs on the machine.
  fs::write(web.config(), keep)?;
  let call: Call = serde_json::from_value(json!({ "method": "setOptions", "params": on }))?;
  let api = web.api.clone();
  tokio::task::spawn_blocking(move || api.call(call).map_err(|e| e.to_string())).await??;
  assert!(fs::read_to_string(web.config())?.contains("terminal = true"));
  Ok(())
}

/// Runs the test `name` in a process of its own, whose account has a plain
/// shell and an empty home folder. Returns whether this is that process.
fn in_plain_account(name: &str) -> TestResult<bool> {
  const MARK: &str = "KIMQUY_TEST_PLAIN_ACCOUNT";
  if std::env::var_os(MARK).is_some() {
    return Ok(true);
  }
  let home = tempfile::tempdir()?;
  let ran = Command::new(std::env::current_exe()?)
    .args(["--exact", name, "--nocapture"])
    .env(MARK, "1")
    .env("HOME", home.path())
    .env("SHELL", "/bin/bash")
    .output()?;
  if ran.status.success() {
    return Ok(false);
  }
  let said = [ran.stdout, ran.stderr].concat();
  Err(String::from_utf8_lossy(&said).into_owned().into())
}

/// Whether the process `id` runs. One that ended and that nobody asked about
/// yet does not.
fn runs(id: &str) -> TestResult<bool> {
  let state = Command::new("ps")
    .args(["-o", "stat=", "-p", id])
    .output()?;
  let state = String::from_utf8(state.stdout)?;
  Ok(!state.trim().is_empty() && !state.trim().starts_with('Z'))
}

async fn is_gone(id: &str) -> TestResult<bool> {
  for _ in 0..100 {
    if !runs(id)? {
      return Ok(true);
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
  }
  Ok(false)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_runs_and_ends_with_all_it_started() -> TestResult {
  if !in_plain_account("a_shell_runs_and_ends_with_all_it_started")? {
    return Ok(());
  }
  let web = Interface::serve(ON).await?;
  let mut browser = web.shell().await?;
  browser.keys("echo sum=$((40 + 2)) $TERM\n").await?;
  assert_eq!(browser.line_after("sum=42 ").await?, "xterm-256color");
  let size = json!({ "resize": { "columns": 132, "rows": 43 } });
  browser.say(&size).await?;
  browser.keys("echo size=$(stty size)\n").await?;
  assert_eq!(browser.line_after("size=4").await?, "3 132");
  browser.keys("echo letters=\u{1ebf}$((1))\n").await?;
  assert_eq!(browser.line_after("letters=\u{1ebf}1").await?, "");

  // Jobs in the background, one of which does not mind that the terminal is
  // gone, and a command that is typed half when the browser goes.
  browser.keys("sleep 300 &\n").await?;
  let first = browser.number("$!").await?;
  browser
    .keys("(trap '' HUP TERM; while :; do sleep 1; done) &\n")
    .await?;
  let second = browser.number("$!").await?;
  let shell = browser.number("$$").await?;
  for id in [&shell, &first, &second] {
    assert!(runs(id)?, "{id}");
  }
  let half = web.work.path().join("half");
  browser.keys(&format!("touch {}", half.display())).await?;
  tokio::time::sleep(Duration::from_millis(300)).await;
  drop(browser);
  for id in [&shell, &first, &second] {
    assert!(is_gone(id).await?, "{id}");
  }
  assert!(!half.exists(), "a command nobody sent ran");

  // A program that writes without end stops while the browser reads nothing,
  // and hears what is typed: the shell answers again once Ctrl+C ended it.
  let mut browser = web.shell().await?;
  let shell = browser.number("$$").await?;
  browser.keys("yes\n").await?;
  tokio::time::sleep(Duration::from_millis(500)).await;
  browser.keys("\u{3}").await?;
  assert_eq!(browser.number("$$").await?, shell);
  browser.keys("exit 3\n").await?;
  assert_eq!(browser.told().await?, json!({ "ended": { "code": 3 } }));
  assert_eq!(browser.told().await?, Value::Null);

  // Much output comes in few messages, however little the system gives at a
  // time.
  let mut browser = web.shell().await?;
  browser.number("$$").await?;
  let (bytes, messages) = browser.output_of("yes | head -c 1000000").await?;
  assert!(bytes >= 1_000_000, "{bytes}");
  assert!(messages < 5000, "{messages}");

  // A page gets no more than it can show soon, and the rest once it did.
  browser
    .keys("yes | head -c 2000000; echo 'l'ast=1\n")
    .await?;
  let waiting = browser.unshown().await;
  assert!((1 << 20..1_200_000).contains(&waiting), "{waiting}");
  browser.showed(waiting).await;
  assert_eq!(browser.line_after("last=").await?, "1");
  browser.keys("exit\n").await?;
  assert_eq!(browser.told().await?, json!({ "ended": { "code": 0 } }));

  // Places are given back, and no more than there are.
  let mut open = Vec::new();
  for _ in 0..8 {
    open.push(web.shell().await?);
  }
  assert_eq!(web.begin(&web.token).await?.1["reason"], "busy");
  let mut last = open.pop().ok_or("no shell")?;
  let shell = last.number("$$").await?;
  assert!(runs(&shell)?);

  // Serving ends once the shells did.
  let _ = web.stop.send(());
  timeout(PATIENCE, web.serving).await???;
  assert!(!runs(&shell)?);
  assert_eq!(last.told().await?["reason"], "failed");
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_browser_stays_signed_in_to_two_nodes_at_one_address() -> TestResult {
  let (one, other) = (Interface::serve("").await?, Interface::serve("").await?);
  let name = |web: &Interface| {
    web
      .session
      .split_once('=')
      .map(|(name, _)| name.to_string())
  };
  assert_ne!(name(&one), name(&other));
  // The browser sends the cookies of both to each.
  let both = format!("{}; {}", other.session, one.session);
  let own = format!("http://{}", one.address);
  assert!(one.socket(Some(&own), &both).await?.is_ok());
  let refused = one.socket(Some(&own), &other.session).await?;
  assert_eq!(refused.err(), Some(401));
  Ok(())
}
