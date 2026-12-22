//! Twenty local nodes hold the shards of a catalog coded 4+4 by placement;
//! no file is lost when 30% of them stop at once, and the rest rebuild the
//! groups that fell below the healing threshold.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs;
use std::path::Path;

use kimquy_catalog::{CatalogId, License, PublisherParams};
use kimquy_content::ContentId;
use kimquy_erasure::{CodingParams, reconstruct_group};
use kimquy_node::{FileInfo, Node, NodeConfig, Upkeep};

type TestResult = Result<(), Box<dyn Error>>;

const NODES: usize = 20;
const STOPPED: usize = 6;
/// Shards per group of the test catalog, and the default healing threshold for it.
const SHARDS: usize = 8;
const THRESHOLD: usize = 7;

fn coding() -> Result<CodingParams, Box<dyn Error>> {
  Ok(CodingParams::new(4, 4)?)
}

fn config(seeds: &[String], catalog: Option<CatalogId>) -> Result<NodeConfig, Box<dyn Error>> {
  // Every node is on 127.0.0.1, one /24 range.
  let mut text = format!(
    "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\ndht_per_range = 20\nseeds = {seeds:?}\n\n[storage]\nquota = \"1 GiB\"\n"
  );
  if let Some(catalog) = catalog {
    text.push_str(&format!("\n[catalog.\"{catalog}\"]\n"));
  }
  Ok(NodeConfig::parse(&text)?)
}

async fn start(folder: &Path, config: NodeConfig) -> Result<Node, Box<dyn Error>> {
  Ok(Node::start(folder, config).await?)
}

/// Runs `count` upkeep rounds on every node at once; returns every report.
async fn rounds(nodes: &[Node], count: usize) -> Result<Vec<Upkeep>, Box<dyn Error>> {
  let mut reports = Vec::new();
  for _ in 0..count {
    for report in n0_future::join_all(nodes.iter().map(|n| n.upkeep())).await {
      reports.push(report?);
    }
  }
  Ok(reports)
}

/// Most upkeep rounds a network gets to settle. A fast machine settles in
/// two or three; a slow one, where answers arrive a round late, takes more.
const MOST_ROUNDS: usize = 10;

/// Runs upkeep rounds on every node at once until one ends without a failed
/// catalog and with `settled` holding; returns every report, or fails after
/// [`MOST_ROUNDS`].
async fn settle(
  nodes: &[Node],
  settled: impl Fn(&[Node]) -> Result<bool, Box<dyn Error>>,
) -> Result<Vec<Upkeep>, Box<dyn Error>> {
  let mut reports = Vec::new();
  for n in 1..=MOST_ROUNDS {
    let began = std::time::Instant::now();
    let round = rounds(nodes, 1).await?;
    let failed: Vec<_> = round.iter().flat_map(|upkeep| &upkeep.failed).collect();
    // A slow machine shows here what holds the network up.
    eprintln!("round {n}: {:.1?}, failed: {failed:?}", began.elapsed());
    let clean = failed.is_empty();
    reports.extend(round);
    if clean && settled(nodes)? {
      return Ok(reports);
    }
  }
  Err(format!("the network did not settle in {MOST_ROUNDS} rounds").into())
}

fn held_count(node: &Node, files: &BTreeMap<ContentId, Vec<u8>>) -> usize {
  files
    .keys()
    .map(|&c| node.store().shards_of(c).map_or(0, |s| s.len()))
    .sum()
}

fn live_of(nodes: &[&Node], content: ContentId) -> usize {
  nodes
    .iter()
    .flat_map(|n| n.store().shards_of(content).unwrap_or_default())
    .map(|id| id.index)
    .collect::<BTreeSet<_>>()
    .len()
}

/// Rebuilds each file from the shards `nodes` hold and compares it.
fn readable(nodes: &[Node], files: &BTreeMap<ContentId, Vec<u8>>) -> TestResult {
  let params = coding()?;
  for (&content, bytes) in files {
    let mut shards = vec![None; params.total()];
    for node in nodes {
      for id in node.store().shards_of(content)? {
        shards[usize::from(id.index)] = node.store().get_shard(id)?;
      }
    }
    assert_eq!(
      &reconstruct_group(&shards, bytes.len() as u64, params)?,
      bytes
    );
  }
  Ok(())
}

/// Distinct shard indices `nodes` hold of the one group of `content`.
fn live(nodes: &[Node], content: ContentId) -> Result<usize, Box<dyn Error>> {
  Ok(
    held(nodes, content)?
      .into_iter()
      .flatten()
      .collect::<BTreeSet<_>>()
      .len(),
  )
}

/// Shard indices each node holds of the one group of `content`.
fn held(nodes: &[Node], content: ContentId) -> Result<Vec<BTreeSet<u16>>, Box<dyn Error>> {
  nodes
    .iter()
    .map(|node| {
      Ok(
        node
          .store()
          .shards_of(content)?
          .into_iter()
          .map(|id| id.index)
          .collect(),
      )
    })
    .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn no_file_is_lost_when_30_percent_of_holders_stop() -> TestResult {
  let folders: Vec<_> = (0..NODES)
    .map(|_| tempfile::tempdir())
    .collect::<Result<_, _>>()?;
  let originals = tempfile::tempdir()?;

  let publisher = start(folders[0].path(), config(&[], None)?).await?;
  let catalog = publisher.publisher().create_catalog(
    "Thư viện",
    "takedown@example.org",
    PublisherParams {
      coding: Some(coding()?),
      ..PublisherParams::default()
    },
    &originals.path().join("recovery.key"),
  )?;
  let mut files = BTreeMap::new();
  for n in 0..3u32 {
    let path = originals.path().join(format!("{n}.bin"));
    let mut bytes = vec![0; 150_000 + 40_000 * n as usize];
    blake3::Hasher::new()
      .update(&n.to_le_bytes())
      .finalize_xof()
      .fill(&mut bytes);
    fs::write(&path, &bytes)?;
    let content = publisher.publisher().publish_file(
      catalog,
      &path,
      FileInfo {
        path: format!("{n}.bin"),
        title: format!("File {n}"),
        media_type: None,
        license: License::Spdx("CC0-1.0".into()),
        attribution: None,
        sources: vec![],
      },
    )?;
    files.insert(content, bytes);
  }
  publisher.upkeep().await?;
  let seeds = vec![publisher.network().invite()?];

  let mut nodes = vec![publisher];
  let subscribers = n0_future::join_all(
    folders[1..]
      .iter()
      .map(|folder| async { start(folder.path(), config(&seeds, Some(catalog))?).await }),
  )
  .await;
  for node in subscribers {
    nodes.push(node?);
  }

  // Holders announce themselves in the first round and find each other in the next.
  let placed = |nodes: &[Node]| -> Result<bool, Box<dyn Error>> {
    for &content in files.keys() {
      let held = held(&nodes[1..], content)?;
      if held.iter().any(|s| s.len() > 1) || live(&nodes[1..], content)? < SHARDS - 1 {
        return Ok(false);
      }
    }
    Ok(true)
  };
  let upkeeps = settle(&nodes, placed).await?;
  for upkeep in &upkeeps[upkeeps.len() - NODES..] {
    assert!(upkeep.failed.is_empty(), "{:?}", upkeep.failed);
  }
  for &content in files.keys() {
    let held = held(&nodes[1..], content)?;
    assert!(
      held.iter().all(|s| s.len() <= 1),
      "one shard per holder: {held:?}"
    );
    assert!(live(&nodes[1..], content)? >= SHARDS - 1, "{held:?}");
  }

  // The publisher and five holders stop at once. They are chosen to take as
  // many shards as possible while every file keeps more than its data shards.
  let mut stopping = vec![0];
  let mut order: Vec<usize> = (1..NODES).collect();
  order.sort_by_key(|&n| std::cmp::Reverse(held_count(&nodes[n], &files)));
  for candidate in order {
    if stopping.len() == STOPPED {
      break;
    }
    let mut trial = stopping.clone();
    trial.push(candidate);
    let rest: Vec<&Node> = (0..NODES)
      .filter(|n| !trial.contains(n))
      .map(|n| &nodes[n])
      .collect();
    if files.keys().all(|&c| live_of(&rest, c) > 4) {
      stopping = trial;
    }
  }
  assert_eq!(stopping.len(), STOPPED);
  let mut survivors = Vec::new();
  for (n, node) in nodes.into_iter().enumerate() {
    if stopping.contains(&n) {
      node.shutdown().await?;
    } else {
      survivors.push(node);
    }
  }
  readable(&survivors, &files)?;
  let below: Vec<usize> = files
    .keys()
    .map(|&c| live(&survivors, c))
    .collect::<Result<_, _>>()?;
  assert!(
    below.iter().any(|&n| n < THRESHOLD),
    "a group fell below the threshold: {below:?}"
  );

  // Audits take the stopped holders' standing away; the survivors then place
  // the stopped holders' shards among themselves. Three failures in a row do
  // so, and a holder that failed an audit just before it stopped needs fewer.
  let mut lost = vec![0; survivors.len()];
  for _ in 0..MOST_ROUNDS {
    let round = n0_future::join_all(survivors.iter().map(|n| n.audit_holders(catalog))).await;
    for (lost, audits) in lost.iter_mut().zip(round) {
      let audits = audits?;
      assert!(audits.failed <= STOPPED, "{audits:?}");
      *lost += audits.lost;
    }
    if lost.iter().all(|&lost| lost >= STOPPED) {
      break;
    }
  }
  assert_eq!(lost, vec![STOPPED; survivors.len()]);
  let healed = |nodes: &[Node]| -> Result<bool, Box<dyn Error>> {
    for &content in files.keys() {
      if live(nodes, content)? < THRESHOLD {
        return Ok(false);
      }
    }
    Ok(true)
  };
  let upkeeps = settle(&survivors, healed).await?;
  let replications = |upkeeps: &[Upkeep]| -> Vec<_> {
    upkeeps
      .iter()
      .flat_map(|u| &u.replicated)
      .map(|(_, r)| r.clone())
      .collect()
  };
  let last = replications(&upkeeps[upkeeps.len() - survivors.len()..]);
  assert!(last.iter().all(|r| r.missing == 0), "{last:?}");
  let all = replications(&upkeeps);
  assert!(all.iter().any(|r| r.rebuilt > 0), "{all:?}");
  for &content in files.keys() {
    assert!(
      live(&survivors, content)? >= THRESHOLD,
      "{:?}",
      held(&survivors, content)?
    );
  }
  readable(&survivors, &files)?;
  for node in survivors {
    node.shutdown().await?;
  }
  Ok(())
}
