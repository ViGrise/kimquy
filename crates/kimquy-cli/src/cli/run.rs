//! The `run` command.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use kimquy_node::{Node, Upkeep};

use super::{error, hex, load_config, stop_requested};

pub fn run(store: &Path, config_path: &Path, interval: u64) -> Result<(), String> {
  let mut config = load_config(config_path)?;
  // The node reads each PDF file it indexes in a process of its own.
  if let Ok(program) = std::env::current_exe() {
    config = config.with_pdf_reader(program, vec!["pdf-text".into()]);
  }
  if config.subscriptions().is_empty() {
    eprintln!(
      "this node follows no catalog; kimquy catalog follow <catalog-id> adds one and asks how much space to give it"
    );
  }
  let runtime = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
  runtime.block_on(async {
    let node = Node::start(store, config).await.map_err(error)?;
    println!("node {}", hex(&node.network().public_key()));
    match node.network().invite() {
      Ok(invite) => println!("invite {invite}"),
      Err(_) => eprintln!(
        "peers cannot call this node yet: no relay in network.relays answered, and it shows no address of its own"
      ),
    }
    let mut troubles = Troubles::default();
    node
      .run_until(Duration::from_secs(interval.max(1)), stop_requested(), |report| {
        for folder in &report.folders {
          if folder.error.is_some() || folder.published.total > 0 || folder.left.total > 0 {
            super::folder::print_report(folder);
          }
        }
        for line in troubles.changes(report) {
          eprintln!("{line}");
        }
        for alert in &report.alerts {
          eprintln!(
            "catalog {}: {} of {} holders needed; {} files below their durability target, {} of them rebuildable only from an external source; see kimquy catalog status {}",
            alert.catalog,
            alert.holders,
            alert.needed,
            alert.below_target,
            alert.needs_source,
            alert.catalog
          );
        }
      })
      .await
      .map_err(error)
  })
}

/// What went wrong in the last round, so a trouble that lasts is told once
/// and its end too.
#[derive(Default)]
struct Troubles(BTreeSet<(String, String)>);

impl Troubles {
  /// The lines to print after a round with `report`.
  fn changes(&mut self, report: &Upkeep) -> Vec<String> {
    let mut found: BTreeSet<(String, String)> = report
      .failed
      .iter()
      .map(|(catalog, reason)| (catalog.to_string(), reason.clone()))
      .collect();
    for (catalog, replication) in &report.replicated {
      if replication.over_quota > 0 {
        let reason = "its storage.quota is used up, so assigned shards are left out";
        found.insert((catalog.to_string(), reason.into()));
      }
    }
    let mut lines: Vec<String> = found
      .difference(&self.0)
      .map(|(catalog, reason)| format!("catalog {catalog}: {reason}"))
      .collect();
    let catalogs = |troubles: &BTreeSet<(String, String)>| -> BTreeSet<String> {
      troubles
        .iter()
        .map(|(catalog, _)| catalog.clone())
        .collect()
    };
    lines.extend(
      catalogs(&self.0)
        .difference(&catalogs(&found))
        .map(|catalog| format!("catalog {catalog}: works again")),
    );
    self.0 = found;
    lines
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use kimquy_catalog::CatalogId;

  #[test]
  fn a_trouble_is_told_when_it_starts_and_when_it_ends() {
    let catalog = CatalogId([1; 32]);
    let failing = Upkeep {
      failed: vec![(catalog, "no holder answered".into())],
      ..Upkeep::default()
    };
    let mut troubles = Troubles::default();
    let started = troubles.changes(&failing);
    assert_eq!(started, [format!("catalog {catalog}: no holder answered")]);
    assert!(troubles.changes(&failing).is_empty());
    let ended = troubles.changes(&Upkeep::default());
    assert_eq!(ended, [format!("catalog {catalog}: works again")]);
    assert!(troubles.changes(&Upkeep::default()).is_empty());
  }
}
