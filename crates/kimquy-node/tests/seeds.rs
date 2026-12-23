//! A node tells which of the seeds it joins through are there.

use std::error::Error;

use kimquy_node::{Node, NodeConfig};

fn config(seeds: &[String]) -> Result<NodeConfig, Box<dyn Error>> {
  Ok(NodeConfig::parse(&format!(
    "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\nseeds = {seeds:?}\n"
  ))?)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_seed_that_went_away_is_told_from_one_that_answers() -> Result<(), Box<dyn Error>> {
  let folders = [
    tempfile::tempdir()?,
    tempfile::tempdir()?,
    tempfile::tempdir()?,
  ];
  let there = Node::start(folders[0].path(), config(&[])?).await?;
  let gone = Node::start(folders[1].path(), config(&[])?).await?;
  let invites = [there.network().invite()?, gone.network().invite()?];
  let gone_key = gone.network().public_key();
  gone.shutdown().await?;

  let node = Node::start(folders[2].path(), config(&invites)?).await?;
  let seeds = node.seeds().await?;
  let told: Vec<_> = seeds
    .iter()
    .map(|seed| (&seed.seed, seed.built_in, seed.nodes.len()))
    .collect();
  assert_eq!(told, [(&invites[0], false, 1), (&invites[1], false, 1)]);
  let (first, second) = (&seeds[0].nodes[0], &seeds[1].nodes[0]);
  assert_eq!(first.public_key, there.network().public_key());
  assert_eq!(second.public_key, gone_key);
  assert!(first.answered && !second.answered, "{seeds:?}");
  node.shutdown().await?;
  there.shutdown().await?;
  Ok(())
}
