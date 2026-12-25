//! What the page may ask of the app.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use data_encoding::BASE64;
use kimquy_api::{Api, ApiError, Call, NotTaken};
use serde_json::{Value, json};
use tauri::ipc::{InvokeBody, Request};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;

use crate::host::NodeHost;
use crate::remote::{RemoteNode, Remotes};

/// File types that only show something when they open. Files come from
/// anyone, so others, programs and pages among them, are saved and never
/// opened.
const VIEWED: [&str; 26] = [
  "pdf", "epub", "txt", "md", "csv", "json", "jpg", "jpeg", "png", "gif", "webp", "tif", "tiff",
  "bmp", "heic", "mp3", "m4a", "ogg", "opus", "flac", "wav", "mp4", "m4v", "mov", "webm", "mkv",
];

/// Runs work that may wait for the disk or the network.
async fn waiting<T: Send + 'static>(
  work: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
) -> Result<T, String> {
  tauri::async_runtime::spawn_blocking(work)
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

/// Answers one call of `kimquy-api`.
#[tauri::command]
pub async fn call(api: State<'_, Api>, request: Call) -> Result<Value, String> {
  let api = api.inner().clone();
  waiting(move || api.call(request)).await
}

/// Adds a piece to a file on its way to the app's own node, and answers how
/// much of the file is there then. The piece is the body of the request, and
/// its headers name the file and how much of it is there.
#[tauri::command]
pub async fn add_piece(api: State<'_, Api>, request: Request<'_>) -> Result<Value, String> {
  let (id, at) = (header(&request, "upload")?, header(&request, "at")?);
  let at = at.parse().map_err(|_| "at is a number of bytes")?;
  let piece = piece(&request)?;
  let api = api.inner().clone();
  waiting(move || match api.add_piece(&id, at, &piece) {
    Ok(here) | Err(NotTaken::Elsewhere(here)) => Ok(json!({ "here": here })),
    Err(NotTaken::Busy) => Ok(json!({ "busy": true })),
    Err(NotTaken::Refused(e)) => Err(e),
  })
  .await
}

fn header(request: &Request<'_>, name: &str) -> Result<String, String> {
  let value = request.headers().get(name).and_then(|v| v.to_str().ok());
  value
    .map(str::to_string)
    .ok_or_else(|| format!("no header {name}"))
}

fn piece(request: &Request<'_>) -> Result<Vec<u8>, String> {
  match request.body() {
    InvokeBody::Raw(piece) => Ok(piece.clone()),
    // Web views that send no bytes as they are send them as a list of numbers.
    InvokeBody::Json(list) => {
      serde_json::from_value(list.clone()).map_err(|_| "a piece of a file is bytes".into())
    }
  }
}

/// Whether the system starts the app as this person signs in.
#[tauri::command]
pub fn starts_with_system(app: AppHandle) -> Result<bool, String> {
  app.autolaunch().is_enabled().map_err(|e| e.to_string())
}

/// Has the system start the app as this person signs in, or no longer.
#[tauri::command]
pub fn start_with_system(app: AppHandle, on: bool) -> Result<(), String> {
  let autolaunch = app.autolaunch();
  let changed = if on {
    autolaunch.enable()
  } else {
    autolaunch.disable()
  };
  changed.map_err(|e| e.to_string())
}

/// Tells the person something through the system, also while the window is
/// closed.
#[tauri::command]
pub fn notify(app: AppHandle, title: String, body: String) -> Result<(), String> {
  let notification = app.notification().builder().title(title).body(body);
  notification.show().map_err(|e| e.to_string())
}

/// Runs the node again after it stopped.
#[tauri::command]
pub fn start_node(host: State<'_, Arc<NodeHost>>) {
  host.start();
}

/// Opens a file with the person's usual program for its type.
#[tauri::command]
pub async fn open_file(app: AppHandle, api: State<'_, Api>, content: String) -> Result<(), String> {
  let cache = app.path().app_cache_dir().map_err(|e| e.to_string())?;
  let api = api.inner().clone();
  let path = waiting(move || {
    let name = viewed_name(&api.record(&content)?.path)?;
    let folder = cache.join("opened").join(&content);
    let path = folder.join(name);
    if !path.exists() {
      fs::create_dir_all(&folder)?;
      api.read(&content, &path)?;
    }
    Ok(path)
  })
  .await?;
  app
    .opener()
    .open_path(path.to_string_lossy(), None::<&str>)
    .map_err(|e| e.to_string())
}

/// Writes a file where the person chose to save it.
#[tauri::command]
pub async fn save_file(api: State<'_, Api>, content: String, out: PathBuf) -> Result<(), String> {
  let api = api.inner().clone();
  waiting(move || {
    // The save dialog already asked about a file in the way. It goes only
    // after the read succeeded.
    let mut partial = out.clone().into_os_string();
    partial.push(".kimquy-new");
    let partial = PathBuf::from(partial);
    if partial.exists() {
      fs::remove_file(&partial)?;
    }
    api.read(&content, &partial)?;
    fs::rename(&partial, &out)?;
    Ok(())
  })
  .await
}

/// Writes a file of a folder the page shows where the person chose to save it.
#[tauri::command]
pub async fn save_folder_file(
  api: State<'_, Api>,
  root: String,
  path: String,
  out: PathBuf,
) -> Result<(), String> {
  let api = api.inner().clone();
  waiting(move || {
    let from = api.folder_file(&root, &path)?;
    let mut partial = out.clone().into_os_string();
    partial.push(".kimquy-new");
    let partial = PathBuf::from(partial);
    let copied = fs::copy(&from, &partial).and_then(|_| fs::rename(&partial, &out));
    if copied.is_err() {
      let _ = fs::remove_file(&partial);
    }
    Ok(copied?)
  })
  .await
}

/// Opens a file of a folder the page shows with the person's usual program
/// for its type.
#[tauri::command]
pub async fn open_folder_file(
  app: AppHandle,
  api: State<'_, Api>,
  root: String,
  path: String,
) -> Result<(), String> {
  let api = api.inner().clone();
  let at = waiting(move || {
    viewed_name(&path)?;
    api.folder_file(&root, &path)
  })
  .await?;
  app
    .opener()
    .open_path(at.to_string_lossy(), None::<&str>)
    .map_err(|e| e.to_string())
}

/// Shows a file of a folder the page shows in the system's file manager.
#[tauri::command]
pub async fn show_folder_file(
  app: AppHandle,
  api: State<'_, Api>,
  root: String,
  path: String,
) -> Result<(), String> {
  let api = api.inner().clone();
  let at = waiting(move || api.folder_file(&root, &path)).await?;
  app
    .opener()
    .reveal_item_in_dir(at)
    .map_err(|e| e.to_string())
}

/// Writes a key that a remote node made for this person, in base64, where they
/// chose to save it. Only they may read the file.
#[tauri::command]
pub async fn save_key(data: String, out: PathBuf) -> Result<(), String> {
  let bytes = BASE64.decode(data.as_bytes()).map_err(|e| e.to_string())?;
  tauri::async_runtime::spawn_blocking(move || crate::remote::write_private(&out, &bytes))
    .await
    .map_err(|e| e.to_string())?
}

/// Runs work with the remote nodes, which waits for the network.
async fn remote<T: Send + 'static>(
  remotes: State<'_, Arc<Remotes>>,
  work: impl FnOnce(&Remotes) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
  let remotes = Arc::clone(remotes.inner());
  tauri::async_runtime::spawn_blocking(move || work(&remotes))
    .await
    .map_err(|e| e.to_string())?
}

/// The remote nodes this user added.
#[tauri::command]
pub fn nodes(remotes: State<'_, Arc<Remotes>>) -> Vec<RemoteNode> {
  remotes.list()
}

/// Adds a remote node by the address of its web interface with its token.
#[tauri::command]
pub async fn add_node(
  remotes: State<'_, Arc<Remotes>>,
  name: String,
  address: String,
) -> Result<RemoteNode, String> {
  remote(remotes, move |r| r.add(&name, &address)).await
}

/// Forgets a remote node.
#[tauri::command]
pub fn remove_node(remotes: State<'_, Arc<Remotes>>, url: String) -> Result<(), String> {
  remotes.remove(&url)
}

/// Makes one call of `kimquy-api` on a remote node.
#[tauri::command]
pub async fn remote_call(
  remotes: State<'_, Arc<Remotes>>,
  url: String,
  request: Value,
) -> Result<Value, String> {
  remote(remotes, move |r| r.call(&url, &request)).await
}

/// Writes a file of a remote node where the person chose to save it.
#[tauri::command]
pub async fn remote_save_file(
  remotes: State<'_, Arc<Remotes>>,
  url: String,
  content: String,
  out: PathBuf,
) -> Result<(), String> {
  remote(remotes, move |r| r.save_file(&url, &content, &out)).await
}

/// Writes a file of a folder of a remote node where the person chose to save
/// it.
#[tauri::command]
pub async fn remote_save_folder_file(
  remotes: State<'_, Arc<Remotes>>,
  url: String,
  root: String,
  path: String,
  out: PathBuf,
) -> Result<(), String> {
  remote(remotes, move |r| {
    r.save_folder_file(&url, &root, &path, &out)
  })
  .await
}

/// Opens the terminal of a remote node in the person's browser. The browser
/// asks for the access token, which never leaves the app.
#[tauri::command]
pub fn open_remote_terminal(
  app: AppHandle,
  remotes: State<'_, Arc<Remotes>>,
  url: String,
) -> Result<(), String> {
  let page = remotes.terminal(&url)?;
  app
    .opener()
    .open_url(page, None::<&str>)
    .map_err(|e| e.to_string())
}

/// Sends a piece of a file to a remote node, and answers the status and the
/// body of what it said. The piece is the body of the request, and its headers
/// name the node, the file and how much of it is there.
#[tauri::command]
pub async fn remote_upload(
  remotes: State<'_, Arc<Remotes>>,
  request: Request<'_>,
) -> Result<Value, String> {
  let url = header(&request, "node")?;
  let (id, at) = (header(&request, "upload")?, header(&request, "at")?);
  let piece = piece(&request)?;
  remote(remotes, move |r| r.upload(&url, &id, &at, &piece)).await
}

/// The name to open a file under, when its type is one that is only viewed.
fn viewed_name(path: &str) -> Result<String, ApiError> {
  let name = Path::new(path)
    .file_name()
    .and_then(|name| name.to_str())
    .unwrap_or_default();
  let viewed = name
    .rsplit_once('.')
    .is_some_and(|(_, ending)| VIEWED.contains(&ending.to_ascii_lowercase().as_str()));
  if viewed {
    Ok(name.into())
  } else {
    Err(ApiError::Refused(format!(
      "{name} could run as a program or a page; save it and check it first"
    )))
  }
}

#[cfg(test)]
mod tests {
  use super::viewed_name;

  #[test]
  fn only_files_that_show_something_are_opened() {
    for name in ["a/Report.PDF", "reel 1.mp4", "sóng.txt"] {
      assert!(viewed_name(name).is_ok(), "{name}");
    }
    for name in [
      "setup.exe",
      "photo.jpg.command",
      "page.html",
      "x.svg",
      "pdf",
      "run.sh",
      "",
    ] {
      assert!(viewed_name(name).is_err(), "{name}");
    }
  }
}
