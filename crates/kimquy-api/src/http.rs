//! The calls over HTTP, for an interface in a browser.
//!
//! Every answer but the interface's own files needs the access token, which
//! the node makes once and keeps in its store folder, readable by its owner.
//! A browser trades it for a session cookie that scripts cannot read and that
//! other sites cannot send. There is no encryption here: to reach the node
//! from another machine, put a proxy with HTTPS or an SSH tunnel in front.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use axum::Json;
pub use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Path as UrlPath, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use serde::Deserialize;
use serde_json::json;
use tokio_util::io::ReaderStream;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;

use crate::events::{self, Streams};
use crate::terminal::{self, Terminals};
use crate::uploads::NotTaken;
use crate::{Api, ApiError, Call};

/// File in the store folder that keeps the access token.
pub const TOKEN_FILE: &str = "web-token";

/// How the cookie of a browser that gave the token is called, before a word
/// that tells nodes apart: a browser sends the cookies of an address to all its
/// ports, and keeps one of each name.
const COOKIE: &str = "kimquy-session";

/// Most bytes in one piece of a file that a browser sends. Senders choose
/// smaller ones where a proxy on the way takes less.
const MOST_PIECE: usize = 32 << 20;

const CONTENT_POLICY: &str = "default-src 'self'; img-src 'self' data: blob:; media-src blob:; frame-src blob:; style-src 'self' 'unsafe-inline'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// The access token of the node in `store`, made on first use.
pub fn access_token(store: &Path) -> Result<String, ApiError> {
  let path = store.join(TOKEN_FILE);
  match fs::read_to_string(&path) {
    Ok(token) if token.trim().len() == 64 => return Ok(token.trim().into()),
    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
    _ => {}
  }
  let mut bytes = [0; 32];
  getrandom::fill(&mut bytes).map_err(io::Error::other)?;
  let token = data_encoding::HEXLOWER.encode(&bytes);
  let _ = fs::remove_file(&path);
  let mut options = fs::OpenOptions::new();
  options.write(true).create_new(true);
  #[cfg(unix)]
  std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
  io::Write::write_all(&mut options.open(&path)?, token.as_bytes())?;
  Ok(token)
}

#[derive(Clone)]
pub(crate) struct Server {
  pub api: Api,
  pub terminals: Terminals,
  pub streams: Streams,
  /// The hash of what a request proves itself with: the token, or the
  /// session cookie made from it. Hashes compare in constant time.
  token: blake3::Hash,
  session: String,
}

impl Server {
  pub fn is_token(&self, token: &str) -> bool {
    blake3::hash(token.as_bytes()) == self.token
  }

  fn admits(&self, headers: &HeaderMap) -> bool {
    let text = |name| {
      headers
        .get(name)
        .and_then(|v: &HeaderValue| v.to_str().ok())
    };
    let bearer = text(header::AUTHORIZATION)
      .and_then(|value| value.strip_prefix("Bearer "))
      .is_some_and(|token| self.is_token(token));
    let session = blake3::hash(self.session.as_bytes());
    let cookie = text(header::COOKIE)
      .into_iter()
      .flat_map(|cookies| cookies.split(';'))
      .filter_map(|cookie| cookie.trim().split_once('='))
      .any(|(_, value)| blake3::hash(value.as_bytes()) == session);
    bearer || cookie
  }
}

/// Routes, and the terminals opened through them, which end when serving does.
pub struct Site {
  router: Router,
  terminals: Option<Terminals>,
  streams: Streams,
}

impl From<Router> for Site {
  fn from(router: Router) -> Self {
    Self {
      router,
      terminals: None,
      streams: Streams::default(),
    }
  }
}

/// The routes: `/api/site`, `/api/session`, `/api/call`,
/// `/api/files/{content}`, `/api/folder-files`, `/api/uploads/{id}/{at}`,
/// `/api/terminal`, `/api/events`, and the interface in the folder `files`, when it is given.
pub fn router(api: Api, token: &str, files: Option<PathBuf>) -> Site {
  let terminals = Terminals::default();
  let streams = Streams::default();
  let server = Server {
    api: api.over_http(),
    terminals: terminals.clone(),
    streams: streams.clone(),
    token: blake3::hash(token.as_bytes()),
    session: blake3::derive_key("kimquy web session v1", token.as_bytes())
      .iter()
      .map(|b| format!("{b:02x}"))
      .collect(),
  };
  let guarded = Router::new()
    .route("/api/call", post(call))
    .route("/api/files/{content}", get(download))
    .route("/api/folder-files", get(download_from_folder))
    .route(
      "/api/uploads/{id}/{at}",
      put(upload).layer(DefaultBodyLimit::max(MOST_PIECE)),
    )
    .route("/api/terminal", get(terminal::open))
    .route("/api/events", get(events::stream))
    .route_layer(from_fn_with_state(server.clone(), admit));
  let router = Router::new()
    .route("/api/session", post(session))
    .route("/api/site", get(async || Json(json!({ "guest": false }))))
    .merge(guarded)
    .with_state(server);
  Site {
    router: with_interface(router, files),
    terminals: Some(terminals),
    streams,
  }
}

/// Adds the interface in the folder `files`, when it is given, and the
/// headers every answer carries.
pub(crate) fn with_interface(mut router: Router, files: Option<PathBuf>) -> Router {
  if let Some(files) = files {
    let page = ServeFile::new(files.join("index.html"));
    router = router.fallback_service(ServeDir::new(files).fallback(page));
  }
  let fixed =
    |name, value| SetResponseHeaderLayer::overriding(name, HeaderValue::from_static(value));
  router
    .layer(fixed(header::CONTENT_SECURITY_POLICY, CONTENT_POLICY))
    .layer(fixed(header::X_CONTENT_TYPE_OPTIONS, "nosniff"))
    .layer(fixed(header::REFERRER_POLICY, "no-referrer"))
}

/// Serves `site` on `listener` until `stop` completes, and then ends its
/// terminals.
pub async fn serve(
  listener: tokio::net::TcpListener,
  site: impl Into<Site>,
  stop: impl Future<Output = ()> + Send + 'static,
) -> io::Result<()> {
  let Site {
    router,
    terminals,
    streams,
  } = site.into();
  let ending = terminals.clone();
  let stop = async move {
    stop.await;
    streams.stop();
    if let Some(terminals) = ending {
      terminals.stop();
    }
  };
  let served = axum::serve(listener, router)
    .with_graceful_shutdown(stop)
    .await;
  if let Some(terminals) = terminals {
    terminals.stopped().await;
  }
  served
}

pub(crate) fn failure(status: StatusCode, message: impl std::fmt::Display) -> Response {
  (status, Json(json!({ "error": message.to_string() }))).into_response()
}

async fn admit(State(server): State<Server>, request: Request, next: Next) -> Response {
  if server.admits(request.headers()) {
    next.run(request).await
  } else {
    failure(
      StatusCode::UNAUTHORIZED,
      "open the address that kimquy run prints, which carries the access token",
    )
  }
}

#[derive(Deserialize)]
struct Login {
  token: String,
}

async fn session(State(server): State<Server>, Json(login): Json<Login>) -> Response {
  if !server.is_token(&login.token) {
    return failure(StatusCode::UNAUTHORIZED, "wrong access token");
  }
  let node = &blake3::hash(server.session.as_bytes()).to_hex()[..8];
  let cookie = format!(
    "{COOKIE}-{node}={}; Path=/; HttpOnly; SameSite=Strict; Max-Age=31536000",
    server.session
  );
  ([(header::SET_COOKIE, cookie)], Json(json!({}))).into_response()
}

async fn call(State(server): State<Server>, Json(call): Json<Call>) -> Response {
  match tokio::task::spawn_blocking(move || server.api.call(call)).await {
    // An answer may carry a key made for the person who asked.
    Ok(Ok(answer)) => ([(header::CACHE_CONTROL, "no-store")], Json(answer)).into_response(),
    Ok(Err(e)) => failure(StatusCode::UNPROCESSABLE_ENTITY, e),
    Err(e) => failure(StatusCode::INTERNAL_SERVER_ERROR, e),
  }
}

/// Takes a piece of a file, of which `at` bytes are here. A sender that is
/// wrong about that learns where the file goes on.
async fn upload(
  State(server): State<Server>,
  UrlPath((id, at)): UrlPath<(String, u64)>,
  piece: Bytes,
) -> Response {
  match tokio::task::spawn_blocking(move || server.api.add_piece(&id, at, &piece)).await {
    Ok(Ok(here)) => Json(json!({ "here": here })).into_response(),
    Ok(Err(NotTaken::Elsewhere(here))) => {
      (StatusCode::CONFLICT, Json(json!({ "here": here }))).into_response()
    }
    Ok(Err(NotTaken::Busy)) => failure(
      StatusCode::SERVICE_UNAVAILABLE,
      "an earlier piece of this file is being written",
    ),
    Ok(Err(NotTaken::Refused(e))) => failure(StatusCode::UNPROCESSABLE_ENTITY, e),
    Err(e) => failure(StatusCode::INTERNAL_SERVER_ERROR, e),
  }
}

/// Reads a file from the network and sends it as a download.
async fn download(State(server): State<Server>, UrlPath(content): UrlPath<String>) -> Response {
  let read = tokio::task::spawn_blocking(move || {
    let record = server.api.record(&content)?;
    let scratch = server.api.places().store.join("tmp");
    fs::create_dir_all(&scratch)?;
    let mut name = [0; 8];
    getrandom::fill(&mut name).map_err(io::Error::other)?;
    let out = scratch.join(format!("web-{}", data_encoding::HEXLOWER.encode(&name)));
    server.api.read(&content, &out)?;
    let file = fs::File::open(&out)?;
    // The open file stays readable, and no other program can find it.
    fs::remove_file(&out)?;
    let name = record.path.rsplit('/').next().unwrap_or("file").to_string();
    Ok((name, file))
  })
  .await;
  sent(read)
}

#[derive(Deserialize)]
struct FolderFile {
  root: String,
  path: String,
}

/// Sends a file below one of the folders the interface shows.
async fn download_from_folder(
  State(server): State<Server>,
  Query(FolderFile { root, path }): Query<FolderFile>,
) -> Response {
  let read = tokio::task::spawn_blocking(move || {
    let at = server.api.folder_file(&root, &path)?;
    let name = at.file_name().unwrap_or_default().to_string_lossy();
    Ok((name.into_owned(), fs::File::open(&at)?))
  })
  .await;
  sent(read)
}

/// The answer that has a browser save a file under its name.
fn sent(read: Result<Result<(String, fs::File), ApiError>, tokio::task::JoinError>) -> Response {
  let read = read.map(|read| {
    let (name, file) = read?;
    let length = file.metadata()?.len();
    Ok::<_, ApiError>((name, length, file))
  });
  let (name, length, file) = match read {
    Ok(Ok(read)) => read,
    Ok(Err(e)) => return failure(StatusCode::UNPROCESSABLE_ENTITY, e),
    Err(e) => return failure(StatusCode::INTERNAL_SERVER_ERROR, e),
  };
  // A file that grows meanwhile is sent as long as it was.
  let file = tokio::io::AsyncReadExt::take(tokio::fs::File::from_std(file), length);
  let body = Body::from_stream(ReaderStream::new(file));
  (
    [
      (header::CONTENT_TYPE, "application/octet-stream".to_string()),
      (header::CONTENT_LENGTH, length.to_string()),
      (header::CONTENT_DISPOSITION, attachment(&name)),
    ],
    body,
  )
    .into_response()
}

/// The header value that has a browser save a file as `name`.
pub(crate) fn attachment(name: &str) -> String {
  // RFC 5987, so any name travels as ASCII.
  let encoded: String = name
    .bytes()
    .map(|b| match b {
      b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' => char::from(b).to_string(),
      _ => format!("%{b:02X}"),
    })
    .collect();
  format!("attachment; filename*=UTF-8''{encoded}")
}
