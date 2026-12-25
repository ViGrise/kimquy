//! The Kimquy desktop app: a window over a node.
//!
//! The app runs a node of its own, or uses the one `kimquy run` already runs
//! on the same store folder. The page makes the calls of `kimquy-api`, the
//! same ones a browser makes over HTTP.

mod commands;
mod host;
mod remote;

use std::path::Path;
use std::sync::Arc;

use kimquy_api::Api;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, RunEvent, WindowEvent};

use host::{NodeHost, places_of_this_user};

/// First argument of this program when it reads a PDF file for the node.
pub const PDF_TEXT: &str = "pdf-text";

/// Argument of this program when the system starts it as a person signs in: the
/// node runs, and the window waits until it is asked for.
const IN_BACKGROUND: &str = "--background";

/// Whether the program with the arguments `args` keeps its window closed.
fn in_background(args: impl IntoIterator<Item = String>) -> bool {
  args.into_iter().any(|arg| arg == IN_BACKGROUND)
}

/// Writes the text of the PDF file `file` to `out`.
pub fn write_pdf_text(file: &Path, out: &Path) -> Result<(), String> {
  kimquy_search::write_pdf_text(file, out).map_err(|e| e.to_string())
}

/// Runs the app until the person quits it.
pub fn run() -> Result<(), String> {
  let filter = std::env::var("RUST_LOG")
    .ok()
    .filter(|filter| !filter.is_empty());
  let logs = kimquy_telemetry::setup(filter.as_deref(), kimquy_telemetry::Format::Text)?;
  let app = tauri::Builder::default()
    .plugin(tauri_plugin_single_instance::init(|app, args, _| {
      if !in_background(args) {
        show(app);
      }
    }))
    .plugin(
      tauri_plugin_autostart::Builder::new()
        .arg(IN_BACKGROUND)
        .build(),
    )
    .plugin(tauri_plugin_dialog::init())
    .plugin(tauri_plugin_notification::init())
    .plugin(tauri_plugin_opener::init())
    .setup(move |app| {
      let places = places_of_this_user()?;
      let host = Arc::new(NodeHost::new(places.clone(), app.handle().clone(), logs));
      host.start();
      app.manage(Api::new(places, host.clone()));
      app.manage(host);
      let config = app.path().app_config_dir().map_err(|e| e.to_string())?;
      app.manage(Arc::new(remote::Remotes::open(config.join("nodes.json"))?));
      tray(app.handle())?;
      if !in_background(std::env::args()) {
        show(app.handle());
      }
      Ok(())
    })
    .on_window_event(|window, event| {
      // The node keeps serving while the window is closed. Quitting, from
      // the tray menu or the app menu, stops both.
      if let WindowEvent::CloseRequested { api, .. } = event {
        api.prevent_close();
        let _ = window.hide();
      }
    })
    .invoke_handler(tauri::generate_handler![
      commands::call,
      commands::starts_with_system,
      commands::start_with_system,
      commands::notify,
      commands::start_node,
      commands::add_piece,
      commands::open_file,
      commands::save_file,
      commands::save_folder_file,
      commands::open_folder_file,
      commands::show_folder_file,
      commands::save_key,
      commands::nodes,
      commands::add_node,
      commands::remove_node,
      commands::remote_call,
      commands::remote_save_file,
      commands::remote_save_folder_file,
      commands::remote_upload,
      commands::open_remote_terminal,
    ])
    .build(tauri::generate_context!())
    .map_err(|e| e.to_string())?;
  app.run(|app, event| match event {
    RunEvent::Exit => {
      if let Some(host) = app.try_state::<Arc<NodeHost>>() {
        host.stop();
      }
    }
    #[cfg(target_os = "macos")]
    RunEvent::Reopen { .. } => show(app),
    _ => {}
  });
  Ok(())
}

fn show(app: &AppHandle) {
  if let Some(window) = app.get_webview_window("main") {
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
  }
}

fn tray(app: &AppHandle) -> tauri::Result<()> {
  let open = MenuItem::with_id(app, "open", "Open Kimquy", true, None::<&str>)?;
  let quit = MenuItem::with_id(app, "quit", "Quit and stop the node", true, None::<&str>)?;
  let mut tray = TrayIconBuilder::with_id("main")
    .tooltip("Kimquy")
    .menu(&Menu::with_items(app, &[&open, &quit])?)
    .on_menu_event(|app, event| match event.id().as_ref() {
      "open" => show(app),
      "quit" => app.exit(0),
      _ => {}
    });
  if let Some(icon) = app.default_window_icon() {
    tray = tray.icon(icon.clone());
  }
  tray.build(app)?;
  Ok(())
}

#[cfg(test)]
mod tests {
  use serde_json::Value;

  /// The file of a system replaces the whole list of windows, so each one has
  /// to leave dropped files to the page.
  #[test]
  fn every_system_leaves_dropped_files_to_the_page_and_the_window_to_the_program()
  -> Result<(), serde_json::Error> {
    for file in [
      include_str!("../tauri.conf.json"),
      include_str!("../tauri.macos.conf.json"),
      include_str!("../tauri.windows.conf.json"),
    ] {
      let config: Value = serde_json::from_str(file)?;
      let window = &config["app"]["windows"][0];
      assert_eq!(window["dragDropEnabled"], false);
      // The program shows it, unless it runs in the background.
      assert_eq!(window["visible"], false);
    }
    Ok(())
  }
}
