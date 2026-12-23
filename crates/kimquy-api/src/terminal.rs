//! Shells of the node's machine in a browser, over a WebSocket.
//!
//! The access token gives a browser every call, but a shell gives it the whole
//! account of the node. So `web.terminal` turns shells on, which only the
//! configuration file on the machine does, and each one asks for the access
//! token again: a session that was left open is not enough. What is typed and
//! shown is never logged.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::extract::ws::{Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
use tokio::time::{MissedTickBehavior, interval, sleep_until, timeout};

use crate::http::{Server, failure};
use crate::shell::{Output, Shell, Size, Told};

/// Most shells at once.
const MOST: u32 = 8;
/// Most bytes in one message of a browser, such as a pasted text.
const MOST_TYPED: usize = 1 << 20;
/// How long a person may look for the access token.
const TO_SIGN_IN: Duration = Duration::from_secs(60);
/// How often the browser is asked whether it is there, and the configuration
/// file whether terminals are still on.
const ASK_AGAIN: Duration = Duration::from_secs(30);
/// How long a browser that says nothing, not even that it is there, keeps its
/// shell.
const SILENT: Duration = Duration::from_secs(90);
/// The least time between two messages with output, in which more of it
/// gathers. The first after a pause, such as a letter that was just typed,
/// goes at once.
const GATHER: Duration = Duration::from_millis(4);
/// Most bytes on their way to the browser that its page has not shown. A page
/// takes messages in faster than it shows them, and drops what is too much.
const MOST_UNSHOWN: u64 = 1 << 20;
/// How long the last output of a shell that exited may take.
const LAST_OUTPUT: Duration = Duration::from_millis(300);
const ALL_LAST_OUTPUT: Duration = Duration::from_secs(3);
/// How long the browser has to take the last words.
const TO_CLOSE: Duration = Duration::from_secs(2);

/// The shells that run.
#[derive(Clone)]
pub(crate) struct Terminals {
  free: Arc<Semaphore>,
  stop: watch::Sender<bool>,
}

impl Default for Terminals {
  fn default() -> Self {
    Self {
      free: Arc::new(Semaphore::new(MOST as usize)),
      stop: watch::Sender::new(false),
    }
  }
}

impl Terminals {
  /// Ends every shell and lets none begin.
  pub fn stop(&self) {
    self.stop.send_replace(true);
  }

  /// Waits until every shell ended.
  pub async fn stopped(&self) {
    let _ = self.free.acquire_many(MOST).await;
  }
}

/// Why no shell runs, in a word for the interface.
#[derive(Clone, Copy)]
enum Reason {
  Token,
  Disabled,
  Busy,
  Failed,
}

struct Refusal(Reason, String);

impl Refusal {
  fn failed(why: impl Into<String>) -> Self {
    Self(Reason::Failed, why.into())
  }

  fn disabled() -> Self {
    let why = "terminals are off; web.terminal in the node's configuration file turns them on";
    Self(Reason::Disabled, why.into())
  }

  fn message(&self) -> Message {
    let reason = match self.0 {
      Reason::Token => "token",
      Reason::Disabled => "disabled",
      Reason::Busy => "busy",
      Reason::Failed => "failed",
    };
    text(&json!({ "error": self.1, "reason": reason }))
  }
}

fn text(message: &serde_json::Value) -> Message {
  Message::Text(Utf8Bytes::from(message.to_string()))
}

/// The first message of a browser.
#[derive(Deserialize)]
struct Begin {
  token: String,
  #[serde(flatten)]
  size: Size,
}

/// What a browser says in words; what is typed comes as bytes.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Words {
  /// The window of the terminal has another size.
  Resize(Size),
  /// The page showed this many more bytes.
  Shown(u32),
}

/// Opens a terminal for a page of this interface.
pub(crate) async fn open(
  State(server): State<Server>,
  headers: HeaderMap,
  upgrade: WebSocketUpgrade,
) -> Response {
  // A browser lets any site open a WebSocket to any other, and says which.
  if !is_own_page(&headers) {
    return failure(
      StatusCode::FORBIDDEN,
      "a terminal opens from the node's own pages; a proxy in front has to pass on the header Host",
    );
  }
  upgrade
    .max_message_size(MOST_TYPED)
    .max_frame_size(MOST_TYPED)
    .on_upgrade(async move |socket| serve(server, socket).await)
}

/// Whether the page that asks came from the address it asks.
fn is_own_page(headers: &HeaderMap) -> bool {
  let text = |name| headers.get(name).and_then(|value| value.to_str().ok());
  let origin = text(header::ORIGIN).and_then(|origin| origin.split_once("://"));
  match (origin, text(header::HOST)) {
    (Some((_, origin)), Some(host)) => origin.eq_ignore_ascii_case(host),
    _ => false,
  }
}

async fn serve(server: Server, socket: WebSocket) {
  let (mut sink, mut stream) = socket.split();
  let Some(last) = converse(&server, &mut sink, &mut stream).await else {
    return;
  };
  // A socket that closes with words of the browser unread takes back its own
  // last words, so the browser closes first.
  let _ = timeout(TO_CLOSE, async {
    sink.send(last).await?;
    sink.send(Message::Close(None)).await?;
    while let Some(Ok(_)) = stream.next().await {}
    Ok::<_, axum::Error>(())
  })
  .await;
}

/// Runs a shell for the browser until either ends or serving does, and
/// returns the last message for a browser that is there.
async fn converse(
  server: &Server,
  sink: &mut SplitSink<WebSocket, Message>,
  stream: &mut SplitStream<WebSocket>,
) -> Option<Message> {
  let mut stop = server.terminals.stop.subscribe();
  let stopping = || Some(Refusal::failed("the node stops").message());
  let signed_in = tokio::select! {
    signed_in = sign_in(server, stream) => signed_in?,
    _ = stop.wait_for(|stop| *stop) => return stopping(),
  };
  let size = match signed_in {
    Ok(size) => size,
    Err(refusal) => return Some(refusal.message()),
  };
  let Ok(place) = Arc::clone(&server.terminals.free).try_acquire_owned() else {
    let why = format!("{MOST} terminals are open already; close one");
    return Some(Refusal(Reason::Busy, why).message());
  };
  let places = server.api.places().clone();
  let start = move || {
    let (shell, told) = Shell::start(size, &places)?;
    tracing::info!(shell = shell.name, "A terminal opened");
    let since = Instant::now();
    let running = Running {
      shell,
      since,
      _place: place,
    };
    Ok::<_, String>((running, told))
  };
  let started = tokio::task::spawn_blocking(start).await;
  let (mut running, told) = match started.map_err(|e| e.to_string()).flatten() {
    Ok(started) => started,
    Err(why) => {
      tracing::warn!(error = %why, "A terminal did not open");
      return Some(Refusal::failed(why).message());
    }
  };
  let begun = text(&json!({ "started": { "shell": running.shell.name } }));
  let (showed, shown) = watch::channel(0);
  let talk = async {
    sink.send(begun).await.ok()?;
    show(server, sink, told, shown).await
  };
  let last = tokio::select! {
    last = talk => last,
    () = listen(stream, &running.shell, &showed) => None,
    _ = stop.wait_for(|stop| *stop) => stopping(),
  };
  let _ = tokio::task::spawn_blocking(move || running.shell.end()).await;
  last
}

/// A shell that runs, which holds one of the places until it ended.
struct Running {
  shell: Shell,
  since: Instant,
  _place: OwnedSemaphorePermit,
}

impl Drop for Running {
  fn drop(&mut self) {
    let seconds = self.since.elapsed().as_secs();
    tracing::info!(shell = self.shell.name, seconds, "A terminal ended");
  }
}

/// Waits for the access token; `None` when the browser goes away.
async fn sign_in(
  server: &Server,
  stream: &mut SplitStream<WebSocket>,
) -> Option<Result<Size, Refusal>> {
  let first = async {
    loop {
      match stream.next().await {
        Some(Ok(Message::Text(first))) => return Some(first),
        Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
        _ => return None,
      }
    }
  };
  let Ok(first) = timeout(TO_SIGN_IN, first).await else {
    let why = "no access token came in time";
    return Some(Err(Refusal(Reason::Token, why.into())));
  };
  // Why a message is wrong could tell what it holds.
  let Ok(begin) = serde_json::from_str::<Begin>(&first?) else {
    let why = "the first message holds the access token, columns and rows";
    return Some(Err(Refusal::failed(why)));
  };
  if !server.is_token(begin.token.trim()) {
    tracing::warn!("A terminal was refused: wrong access token");
    return Some(Err(Refusal(Reason::Token, "wrong access token".into())));
  }
  Some(match is_on(server).await {
    Ok(true) => Ok(begin.size),
    Ok(false) => Err(Refusal::disabled()),
    Err(why) => Err(Refusal::failed(why)),
  })
}

/// Whether the configuration file has terminals on now.
async fn is_on(server: &Server) -> Result<bool, String> {
  let api = server.api.clone();
  tokio::task::spawn_blocking(move || api.terminal())
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

/// Sends what the shell writes, until it exits; `None` when the browser went
/// away. A page that shows it slowly slows the shell down: `shown` is how many
/// bytes it showed.
async fn show(
  server: &Server,
  sink: &mut SplitSink<WebSocket, Message>,
  told: Told,
  mut shown: watch::Receiver<u64>,
) -> Option<Message> {
  let Told {
    mut output,
    mut code,
  } = told;
  let mut ask = interval(ASK_AGAIN);
  ask.set_missed_tick_behavior(MissedTickBehavior::Delay);
  let mut writes = true;
  let mut next = Instant::now();
  let mut sent = 0_u64;
  let code = loop {
    let is_behind = sent.saturating_sub(*shown.borrow_and_update()) >= MOST_UNSHOWN;
    tokio::select! {
      Ok(()) = shown.changed(), if is_behind => {}
      piece = take_at(next, &mut output), if writes && !is_behind => match piece {
        Some(piece) => {
          sent += piece.len() as u64;
          sink.send(Message::Binary(piece.into())).await.ok()?;
          next = Instant::now() + GATHER;
        }
        None => writes = false,
      },
      code = &mut code => break code.ok().flatten(),
      _ = ask.tick() => {
        sink.send(Message::Ping(Default::default())).await.ok()?;
        if matches!(is_on(server).await, Ok(false)) {
          return Some(Refusal::disabled().message());
        }
      }
    }
  };
  // A program that the shell left in the background may write without end.
  let rest = async {
    while let Ok(Some(piece)) = timeout(LAST_OUTPUT, output.take()).await {
      sink.send(Message::Binary(piece.into())).await?;
    }
    Ok::<_, axum::Error>(())
  };
  let _ = timeout(ALL_LAST_OUTPUT, rest).await;
  Some(text(&json!({ "ended": { "code": code } })))
}

async fn take_at(next: Instant, output: &mut Output) -> Option<Vec<u8>> {
  sleep_until(next.into()).await;
  output.take().await
}

/// Passes on what the browser sends, until it goes away.
async fn listen(stream: &mut SplitStream<WebSocket>, shell: &Shell, showed: &watch::Sender<u64>) {
  while let Ok(Some(Ok(message))) = timeout(SILENT, stream.next()).await {
    match message {
      Message::Binary(keys) => shell.write(keys).await,
      Message::Text(words) => match serde_json::from_str(&words) {
        Ok(Words::Resize(size)) => shell.resize(size),
        Ok(Words::Shown(bytes)) => showed.send_modify(|all| *all += u64::from(bytes)),
        Err(_) => {}
      },
      Message::Close(_) => return,
      Message::Ping(_) | Message::Pong(_) => {}
    }
  }
}
