//! Twenty local nodes hold a catalog's shards by placement; no file is lost
//! when 30% of them stop at once, and the rest heal what the stopped ones held.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs;
use std::path::Path;

use kimquy_catalog::{CatalogId, License};
use kimquy_content::ContentId;
use kimquy_erasure::{CodingParams, reconstruct_group};
use kimquy_node::{FileInfo, Node, NodeConfig, Upkeep};

type TestResult = Result<(), Box<dyn Error>>;

const NODES: usize = 20;
const STOPPED: usize = 6;

fn config(seeds: &[String], catalog: Option<CatalogId>) -> Result<NodeConfig, Box<dyn Error>> {
  // Every node is on 127.0.0.1, one /24 range.
  let mut text = format!(
    "[network]\nbind = \"127.0.0.1:0\"\ndht_per_range = 20\nseeds = {seeds:?}\n\n[storage]\nquota = \"1 GiB\"\n"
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

/// Rebuilds each file from the shards `nodes` hold and compares it.
fn readable(nodes: &[Node], files: &BTreeMap<ContentId, Vec<u8>>) -> TestResult {
  let params = CodingParams::DEFAULT;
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
  let upkeeps = rounds(&nodes, 3).await?;
  for upkeep in &upkeeps {
    assert!(upkeep.failed.is_empty(), "{:?}", upkeep.failed);
  }
  for &content in files.keys() {
    let held = held(&nodes[1..], content)?;
    assert!(held.iter().all(|s| s.len() == 1), "{held:?}");
    let distinct: BTreeSet<u16> = held.iter().flatten().copied().collect();
    assert_eq!(distinct.len(), NODES - 1, "one shard per holder");
  }

  // The publisher and five holders stop at once; the others still hold every file.
  let survivors = nodes.split_off(STOPPED);
  for node in nodes {
    node.shutdown().await?;
  }
  readable(&survivors, &files)?;

  // Three audit rounds take the stopped holders' standing away; the
  // survivors then place the stopped holders' shards among themselves.
  for _ in 0..3 {
    for audits in n0_future::join_all(survivors.iter().map(|n| n.audit_holders(catalog))).await {
      let audits = audits?;
      assert_eq!(audits.failed, STOPPED, "{audits:?}");
    }
  }
  let upkeeps = rounds(&survivors, 2).await?;
  let replications: Vec<_> = upkeeps
    .iter()
    .flat_map(|u| &u.replicated)
    .map(|(_, r)| r)
    .collect();
  assert!(
    replications.iter().all(|r| r.missing == 0),
    "{replications:?}"
  );
  assert!(
    replications.iter().any(|r| r.fetched + r.rebuilt > 0),
    "{replications:?}"
  );
  for &content in files.keys() {
    let held = held(&survivors, content)?;
    let distinct: BTreeSet<u16> = held.iter().flatten().copied().collect();
    assert!(held.iter().all(|s| !s.is_empty()), "{held:?}");
    assert_eq!(distinct.len(), survivors.len(), "{held:?}");
  }
  readable(&survivors, &files)?;
  for node in survivors {
    node.shutdown().await?;
  }
  Ok(())
}
