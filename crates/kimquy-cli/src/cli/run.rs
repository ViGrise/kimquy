//! The `run` command.

use std::path::Path;
use std::time::Duration;

use kimquy_node::Node;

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
    node
      .run_until(Duration::from_secs(interval.max(1)), stop_requested(), |report| {
        for folder in &report.folders {
          if folder.error.is_some() || folder.published.total > 0 || folder.left.total > 0 {
            super::folder::print_report(folder);
          }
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
