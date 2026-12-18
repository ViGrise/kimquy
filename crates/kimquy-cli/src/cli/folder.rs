//! The `folder` commands.

use std::path::Path;

use kimquy_node::{FolderReport, Names, Reply, Request};

use super::args::FolderCommand;
use super::change;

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
  }
}

/// Prints one folder's state, with the files of each kind.
pub fn print_report(report: &FolderReport) {
  println!("{}  (catalog {})", report.path.display(), report.catalog);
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
