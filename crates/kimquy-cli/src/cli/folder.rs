//! The `folder` commands.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kimquy_node::{
  ConfigEdit, FileSettings, FolderReport, Names, NodeConfig, Reply, Request, SIDECAR_SUFFIX,
};

use super::args::{FolderCommand, FolderLicenseArgs};
use super::{change, error, load_config, reload};

pub fn folder(store: &Path, config_path: &Path, command: FolderCommand) -> Result<(), String> {
  match command {
    FolderCommand::Status => {
      let Reply::Folders(folders) = change(store, config_path, Request::FolderStatus)? else {
        return Err("the node sent no folder status".into());
      };
      if folders.is_empty() {
        println!("no publish folder is configured; see [[folder]] in the configuration file");
      }
      for report in &folders {
        print_report(report);
      }
      Ok(())
    }
    FolderCommand::License(args) => license(store, config_path, args),
  }
}

/// Declares a license, or drops what was declared. That of a whole publish
/// folder is in the configuration file.
fn license(store: &Path, config_path: &Path, args: FolderLicenseArgs) -> Result<(), String> {
  let settings = args.license.map(|license| FileSettings {
    license: Some(license),
    basis: args.basis,
    jurisdictions: Some(args.jurisdictions).filter(|codes| !codes.is_empty()),
    attribution: args.attribution,
    title: args.title,
    ..FileSettings::default()
  });
  if let Some(settings) = &settings {
    settings.license().map_err(error)?;
    if settings.title.is_some() && args.paths.len() > 1 {
      return Err("--title goes with one file".into());
    }
  }
  let config = load_config(config_path)?;
  let mut inside: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
  for path in &args.paths {
    let (folder, name) = place(&config, path)?;
    inside.entry(folder).or_default().push(name);
  }
  for (folder, names) in inside {
    let (whole, names): (Vec<_>, Vec<_>) = names.into_iter().partition(String::is_empty);
    let whole = !whole.is_empty();
    if whole {
      let all = settings.clone().unwrap_or_default();
      if all.title.is_some() {
        return Err("--title goes with one file".into());
      }
      let edit = ConfigEdit::FolderLicense(folder.clone(), all);
      NodeConfig::edit(config_path, &[edit]).map_err(error)?;
      eprintln!(
        "changed the license of {} in the configuration file; {}",
        folder.display(),
        reload(store, config_path)?
      );
    }
    if whole {
      let all = vec![String::new()];
      declare(store, config_path, &folder, all, None, args.replace)?;
    }
    if !names.is_empty() {
      let settings = settings.clone();
      declare(store, config_path, &folder, names, settings, args.replace)?;
    }
  }
  Ok(())
}

fn declare(
  store: &Path,
  config_path: &Path,
  folder: &Path,
  names: Vec<String>,
  settings: Option<FileSettings>,
  replace: bool,
) -> Result<(), String> {
  let request = Request::Declare {
    folder: folder.to_path_buf(),
    names,
    settings,
    replace,
  };
  let Reply::Declared(declared) = change(store, config_path, request)? else {
    return Err("the node sent no answer about the declaration".into());
  };
  println!(
    "changed: {} files, {} folders",
    declared.files, declared.folders
  );
  if declared.sidecars.total > 0 {
    println!(
      "left alone, since the {SIDECAR_SUFFIX} file beside them counts: {}",
      declared.sidecars.total
    );
    for name in &declared.sidecars.first {
      println!("  {name}");
    }
  }
  Ok(())
}

/// The publish folder that holds `path`, as the configuration names it, and
/// the path inside it.
fn place(config: &NodeConfig, path: &Path) -> Result<(PathBuf, String), String> {
  let whole = |path: &Path| {
    path
      .canonicalize()
      .map_err(|e| format!("{}: {e}", path.display()))
  };
  let at = whole(path)?;
  for folder in config.folders() {
    let Ok(root) = folder.path.canonicalize() else {
      continue;
    };
    if let Ok(name) = at.strip_prefix(&root) {
      let names: Vec<_> = name
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect();
      return Ok((folder.path.clone(), names.join("/")));
    }
  }
  Err(format!("{} is in no publish folder", path.display()))
}

/// Prints one folder's state, with the files of each kind.
fn print_report(report: &FolderReport) {
  let into = match report.into.as_str() {
    "" => String::new(),
    into => format!(", folder {into}"),
  };
  println!(
    "{}  (catalog {}{into})",
    report.path.display(),
    report.catalog
  );
  if let Some(error) = &report.error {
    println!("  not scanned: {error}");
    return;
  }
  println!("  published: {}", report.unchanged + report.published.total);
  let kinds: [(&str, &Names); 5] = [
    ("published by this scan", &report.published),
    (
      "new or changed, checked at the next upkeep round",
      &report.waiting,
    ),
    ("pending a license", &report.pending),
    ("left the folder", &report.left),
    ("skipped", &report.skipped),
  ];
  for (kind, names) in kinds {
    if names.total == 0 {
      continue;
    }
    println!("  {kind}: {}", names.total);
    for name in &names.first {
      println!("    {name}");
    }
  }
}
