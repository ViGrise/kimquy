//! Nodes tell each other the names their operators chose.

use std::error::Error;

use kimquy_node::{Node, NodeConfig};

fn config(seeds: &[String], name: Option<&str>) -> Result<NodeConfig, Box<dyn Error>> {
  let name = name.map_or(String::new(), |name| format!("name = {name:?}\n"));
  Ok(NodeConfig::parse(&format!(
    "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\nseeds = {seeds:?}\n{name}"
  ))?)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_is_known_by_the_name_it_has_at_the_moment() -> Result<(), Box<dyn Error>> {
  let folders = [
    tempfile::tempdir()?,
    tempfile::tempdir()?,
    tempfile::tempdir()?,
  ];
  let library = Node::start(folders[0].path(), config(&[], Some("Thư viện"))?).await?;
  let key = library.network().public_key();
  let seeds = [library.network().invite()?];
  let nameless = Node::start(folders[1].path(), config(&seeds, None)?).await?;
  let told = nameless.names().await?;
  assert_eq!(told.names, [(key, "Thư viện".to_string())]);
  assert!(!told.more);

  // The library knows the other node, which gives no name.
  assert!(library.names().await?.names.is_empty());

  library
    .reload(config(&[], Some("Thư viện Đà Nẵng"))?)
    .await?;
  let reader = Node::start(folders[2].path(), config(&seeds, None)?).await?;
  let told = reader.names().await?;
  assert_eq!(told.names, [(key, "Thư viện Đà Nẵng".to_string())]);

  reader.shutdown().await?;
  nameless.shutdown().await?;
  library.shutdown().await?;
  Ok(())
}

#[test]
fn a_name_that_hides_characters_is_refused_as_the_configuration_loads() {
  assert!(config(&[], Some("City Library")).is_ok());
  assert!(NodeConfig::parse("[network]\nname = \"City\\u200b Library\"\n").is_err());
  assert!(NodeConfig::parse("[network]\nname = \"\"\n").is_err());
}
