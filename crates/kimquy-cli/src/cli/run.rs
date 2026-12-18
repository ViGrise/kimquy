//! The `run` command.

use std::path::Path;
use std::time::Duration;

use kimquy_node::Node;

use super::{error, hex, load_config};

pub fn run(store: &Path, config_path: &Path, interval: u64) -> Result<(), String> {
  let config = load_config(config_path)?;
  let runtime = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
  runtime.block_on(async {
    let node = Node::start(store, config).await.map_err(error)?;
    println!("node {}", hex(&node.network().public_key()));
    if let Ok(invite) = node.network().invite() {
      println!("invite {invite}");
    }
    let stop = async {
      let _ = tokio::signal::ctrl_c().await;
    };
    node
      .run_until(Duration::from_secs(interval.max(1)), stop)
      .await
      .map_err(error)
  })
}
