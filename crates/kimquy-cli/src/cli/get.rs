//! The `get` command.

use std::path::{Path, PathBuf};

use kimquy_content::ContentId;
use kimquy_node::{ControlClient, Node, Reply, Request};

use super::{absolute, error, load_config};

pub fn get(
  store: &Path,
  config_path: &Path,
  content_id: String,
  out: PathBuf,
) -> Result<(), String> {
  let content: ContentId = content_id.parse()?;
  let out = absolute(&out)?;
  let report = match ControlClient::connect(store).map_err(error)? {
    Some(node) => match node.send(&Request::Read { content, out }).map_err(error)? {
      Reply::Read(report) => report,
      _ => return Err("the node sent no read report".into()),
    },
    None => {
      let config = load_config(config_path)?;
      let runtime = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
      runtime.block_on(async {
        let node = Node::start(store, config).await.map_err(error)?;
        let read = node.read(content, &out).await;
        node.shutdown().await.map_err(error)?;
        read.map_err(error)
      })?
    }
  };
  eprintln!(
    "{} shards from this node, {} from other holders, {} groups from sources",
    report.from_store, report.from_holders, report.from_sources
  );
  Ok(())
}
