//! The page for guests over HTTP: the same interface, over the few calls a
//! guest may make.
//!
//! [`GuestCall`] lists those calls, apart from [`crate::Call`], so a call
//! added there never reaches guests. None changes anything, and the answers
//! carry no address, path or key, except those of this node that its operator
//! shows. Files are sent as they are read,
//! so a download leaves nothing on the disk of the node.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use kimquy_catalog::CatalogId;
use kimquy_node::{
  GuestCatalog, GuestDownload, GuestDownloads, GuestError, GuestFile, GuestHealth, Guests,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::runtime::Handle;
use tokio_util::io::ReaderStream;

use crate::http::{attachment, failure, with_interface};
use crate::view::{files as counted, hex};

/// Bytes read and sent at a time.
const PIECE: usize = 256 << 10;

/// How long a guest may leave a piece untaken before the download ends and
/// makes room for another.
const PATIENCE: Duration = Duration::from_secs(60);

/// What a guest may ask.
#[derive(Debug, Deserialize)]
#[serde(
  tag = "method",
  content = "params",
  rename_all = "camelCase",
  rename_all_fields = "camelCase"
)]
pub enum GuestCall {
  /// The catalogs shown to guests.
  Catalogs,
  /// What the operator shows of the node itself.
  Node,
  /// How safe the files of a catalog are; null until it is known.
  Health {
    /// The catalog.
    catalog: String,
  },
  /// A page of what one folder of a catalog holds.
  CatalogFolder {
    /// The catalog.
    catalog: String,
    /// The folder's path; the top folder when left out.
    #[serde(default)]
    path: String,
    /// Folders and files to pass over, as the page before says.
    #[serde(default)]
    skip: u64,
  },
  /// Files that match words.
  Search {
    /// The words.
    text: String,
    /// Only this catalog.
    catalog: Option<String>,
  },
}

/// The routes: `/api/site`, `/api/call`, `/api/files/{catalog}/{content}`,
/// `/api/events`, the feeds for other programs, and the interface in the folder `files`, when it is given.
pub fn router(guests: Arc<Guests>, files: Option<PathBuf>) -> Router {
  let router = Router::new()
    .route("/api/site", get(site))
    .route("/api/call", post(call))
    .route("/api/files/{catalog}/{content}", get(download))
    .route("/api/events", get(crate::events::for_guests))
    .merge(crate::feeds::router())
    .with_state(guests);
  with_interface(router, files)
}

pub(crate) fn refusal(error: &GuestError) -> Response {
  let status = match error {
    GuestError::NotShown => StatusCode::NOT_FOUND,
    GuestError::NotOffered => StatusCode::FORBIDDEN,
    GuestError::Busy | GuestError::Away => StatusCode::SERVICE_UNAVAILABLE,
    // The reason is for the operator and may name paths or peers.
    GuestError::Node(_) => return failure(StatusCode::BAD_GATEWAY, "the node could not read this"),
  };
  failure(status, error)
}

async fn site(State(guests): State<Arc<Guests>>) -> Response {
  Json(json!({
    "guest": true,
    "name": guests.name(),
    "showsNode": guests.shows_node(),
  }))
  .into_response()
}

fn catalog_id(text: &str) -> Result<CatalogId, GuestError> {
  text.parse().map_err(|_| GuestError::NotShown)
}

async fn call(State(guests): State<Arc<Guests>>, Json(call): Json<GuestCall>) -> Response {
  let runtime = Handle::current();
  let answered = tokio::task::spawn_blocking(move || answer(&guests, call, &runtime)).await;
  match answered {
    Ok(Ok(answer)) => Json(answer).into_response(),
    Ok(Err(e)) => refusal(&e),
    Err(_) => failure(StatusCode::INTERNAL_SERVER_ERROR, "the node failed"),
  }
}

fn answer(guests: &Arc<Guests>, call: GuestCall, runtime: &Handle) -> Result<Value, GuestError> {
  Ok(match call {
    GuestCall::Catalogs => guests.catalogs()?.iter().map(catalog).collect(),
    GuestCall::Node => {
      let shown = guests.about_node(runtime)?;
      json!({
        "about": shown.about.map(|about| json!({
          "publicKey": hex(&about.public_key),
          "version": kimquy_node::VERSION,
          "used": about.used,
          "contacts": about.contacts,
        })),
        "map": shown.map.map(|map| json!({
          "country": map.country,
          "countries": map.countries,
          "unplaced": map.unplaced,
        })),
        "invite": shown.invite,
      })
    }
    GuestCall::Health { catalog } => {
      let catalog = catalog_id(&catalog)?;
      let known = guests.health(catalog)?;
      guests.refresh_health(catalog, runtime);
      known.as_ref().map_or(Value::Null, health)
    }
    GuestCall::CatalogFolder {
      catalog,
      path,
      skip,
    } => {
      let folder = guests.folder(catalog_id(&catalog)?, &path, skip)?;
      let folders = folder
        .folders
        .iter()
        .map(|f| json!({ "name": f.name, "files": f.files, "bytes": f.bytes }));
      json!({
        "folders": folders.collect::<Vec<_>>(),
        "files": folder.files.iter().map(file).collect::<Vec<_>>(),
        "next": folder.next,
      })
    }
    GuestCall::Search { text, catalog } => {
      let only = catalog.as_deref().map(catalog_id).transpose()?;
      guests.search(&text, only)?.iter().map(file).collect()
    }
  })
}

fn catalog(catalog: &GuestCatalog) -> Value {
  json!({
    "id": catalog.catalog.to_string(),
    "name": catalog.name,
    "description": catalog.description,
    "contact": catalog.contact,
    "homepage": catalog.homepage,
    "languages": catalog.languages,
    "files": catalog.files,
    "bytes": catalog.bytes,
    "downloads": match catalog.downloads {
      GuestDownloads::None => "none",
      GuestDownloads::Whole => "whole",
      GuestDownloads::All => "all",
    },
  })
}

fn file(file: &GuestFile) -> Value {
  json!({
    "catalog": file.catalog.to_string(),
    "content": file.content.to_string(),
    "path": file.path,
    "title": file.title,
    "license": file.license,
    "attribution": file.attribution,
    "size": file.size,
    "offered": file.offered,
  })
}

fn health(health: &GuestHealth) -> Value {
  json!({
    "holders": health.holders,
    "piecesPerGroup": health.shards_per_group,
    "checked": health.checked,
    "spread": {
      "enough": counted(&health.spread.enough),
      "below": counted(&health.spread.below),
      "critical": counted(&health.spread.critical),
      "lost": counted(&health.spread.lost),
      "unknown": counted(&health.spread.unknown),
    },
  })
}

/// The bytes a request asks for with one range, such as `bytes=1000-`, by
/// which a browser goes on with a download that broke off. Other forms get
/// the whole file; a range that starts past the end is an error.
fn range(headers: &HeaderMap, size: u64) -> Result<Option<Range<u64>>, ()> {
  let asked = headers
    .get(header::RANGE)
    .and_then(|value| value.to_str().ok())
    .and_then(|value| value.strip_prefix("bytes="))
    .and_then(|range| range.split_once('-'));
  let Some((from, to)) = asked else {
    return Ok(None);
  };
  let range = match (from.parse::<u64>(), to.parse::<u64>()) {
    (Ok(from), Ok(to)) if from <= to => from..to.saturating_add(1).min(size),
    (Ok(from), _) if to.is_empty() => from..size,
    (_, Ok(last)) if from.is_empty() => size.saturating_sub(last)..size,
    _ => return Ok(None),
  };
  if range.is_empty() {
    return Err(());
  }
  Ok(Some(range))
}

async fn download(
  State(guests): State<Arc<Guests>>,
  Path((catalog, content)): Path<(String, String)>,
  headers: HeaderMap,
) -> Response {
  let runtime = Handle::current();
  let etag = format!("\"{content}\"");
  let opened = tokio::task::spawn_blocking(move || {
    let content = content.parse().map_err(|_| GuestError::NotShown)?;
    guests.download(catalog_id(&catalog)?, content, &runtime)
  })
  .await;
  let file = match opened {
    Ok(Ok(file)) => file,
    Ok(Err(e)) => return refusal(&e),
    Err(_) => return failure(StatusCode::INTERNAL_SERVER_ERROR, "the node failed"),
  };
  let size = file.size;
  // The ContentID names the bytes, so a range of another version never fits.
  let same = headers.get(header::IF_RANGE).is_none_or(|v| v == &*etag);
  let part = match range(&headers, size) {
    Ok(part) => part.filter(|_| same),
    Err(()) => {
      let sizes = [(header::CONTENT_RANGE, format!("bytes */{size}"))];
      return (StatusCode::RANGE_NOT_SATISFIABLE, sizes).into_response();
    }
  };
  let mut answer = HeaderMap::new();
  let mut set = |name, value: String| {
    if let Ok(value) = value.parse() {
      answer.insert(name, value);
    }
  };
  set(header::CONTENT_TYPE, "application/octet-stream".into());
  set(header::CONTENT_DISPOSITION, attachment(&file.name));
  set(header::ACCEPT_RANGES, "bytes".into());
  set(header::ETAG, etag);
  let (status, part) = match part {
    Some(part) => {
      let (first, last) = (part.start, part.end - 1);
      set(
        header::CONTENT_RANGE,
        format!("bytes {first}-{last}/{size}"),
      );
      (StatusCode::PARTIAL_CONTENT, part)
    }
    None => (StatusCode::OK, 0..size),
  };
  set(header::CONTENT_LENGTH, (part.end - part.start).to_string());
  (status, answer, send(file, part)).into_response()
}

/// The bytes `part` of `file`, read ahead by one piece and sent no faster
/// than the rates for guests. A read that fails ends the answer short of its
/// length, which a browser takes for a broken download and may resume.
fn send(mut file: GuestDownload, part: Range<u64>) -> Body {
  let (mut out, taken) = tokio::io::duplex(PIECE);
  let pace = file.pace();
  let runtime = Handle::current();
  tokio::task::spawn_blocking(move || {
    let mut at = part.start;
    while at < part.end {
      let length = usize::try_from(part.end - at).map_or(PIECE, |left| left.min(PIECE));
      let Ok(piece) = file.read_at(at, length) else {
        return;
      };
      if piece.is_empty() {
        return;
      }
      let sent = runtime.block_on(async {
        pace.spend(piece.len() as u64).await;
        tokio::time::timeout(PATIENCE, out.write_all(&piece)).await
      });
      if !matches!(sent, Ok(Ok(()))) {
        return;
      }
      at += piece.len() as u64;
    }
  });
  Body::from_stream(ReaderStream::new(taken))
}

#[cfg(test)]
mod tests {
  use super::*;
  use axum::http::HeaderValue;

  #[test]
  fn a_download_goes_on_where_it_broke_off() {
    let asked = |value: &'static str| {
      let headers = HeaderMap::from_iter([(header::RANGE, HeaderValue::from_static(value))]);
      range(&headers, 100)
    };
    assert_eq!(asked("bytes=40-"), Ok(Some(40..100)));
    assert_eq!(asked("bytes=0-0"), Ok(Some(0..1)));
    assert_eq!(asked("bytes=90-500"), Ok(Some(90..100)));
    assert_eq!(asked("bytes=-10"), Ok(Some(90..100)));
    assert_eq!(asked("bytes=100-"), Err(()));
    assert_eq!(asked("bytes=9-3"), Ok(None));
    assert_eq!(asked("bytes=0-1,5-6"), Ok(None));
    assert_eq!(range(&HeaderMap::new(), 100), Ok(None));
  }
}
