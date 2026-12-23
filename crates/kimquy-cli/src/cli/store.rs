//! The `store` commands: listing what the store keeps, and rebuilding its
//! index.

use std::path::Path;

use kimquy_node::{Reply, Request};

use super::args::StoreCommand;
use super::change;

pub fn store(store: &Path, config_path: &Path, command: StoreCommand) -> Result<(), String> {
  match command {
    StoreCommand::Ls { catalog } => {
      let mut after = None;
      loop {
        let Reply::Listing(listing) =
          change(store, config_path, Request::StoreList { catalog, after })?
        else {
          return Err("the node sent no listing".into());
        };
        for file in &listing.files {
          let kept = if file.whole {
            "whole".to_string()
          } else if file.shards > 0 {
            format!("{} shards", file.shards)
          } else {
            "not held".to_string()
          };
          println!(
            "{}  {}  [{}]  {} bytes  {kept}",
            file.catalog, file.path, file.license, file.size
          );
        }
        match listing.files.last() {
          Some(last) if listing.more => after = Some((last.catalog, last.content)),
          _ => return Ok(()),
        }
      }
    }
    StoreCommand::Reindex => {
      let Reply::Reindexed(report) = change(store, config_path, Request::Reindex)? else {
        return Err("the node sent no reindex report".into());
      };
      println!(
        "layouts: {}, shards: {}, missing shards: {}, whole files: {}, removed: {}, skipped layouts: {}, unreadable: {}, files without an owner: {}",
        report.layouts,
        report.shards,
        report.missing_shards,
        report.whole_files,
        report.removed,
        report.skipped_layouts,
        report.unreadable,
        report.unowned.len()
      );
      Ok(())
    }
  }
}
