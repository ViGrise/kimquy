//! A catalog with larger blocks: holders keep the larger shards, and a file
//! reads back from them once its publisher is gone.

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::Path;

use kimquy_catalog::{BlockChoice, License, PublisherParams};
use kimquy_content::BlockSize;
use kimquy_erasure::CodingParams;
use kimquy_node::{FileInfo, Node, NodeConfig};

const NETWORK: &str =
  "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\ndht_per_range = 20\n";
/// Most upkeep rounds the holders get to fetch their shards.
const MOST_ROUNDS: usize = 8;

#[tokio::test(flavor = "multi_thread")]
async fn holders_keep_and_serve_the_shards_of_larger_blocks() -> Result<(), Box<dyn Error>> {
  let work = tempfile::tempdir()?;
  let start = |name: &str, config: String| {
    let folder = work.path().join(name);
    async move { Ok::<_, Box<dyn Error>>(Node::start(&folder, NodeConfig::parse(&config)?).await?) }
  };
  let block = BlockSize::new(4 << 20).ok_or("no such block")?;
  let publisher = start("publisher", NETWORK.into()).await?;
  let catalog = publisher.publisher().create_catalog(
    "Thư viện",
    "takedown@example.org",
    PublisherParams {
      coding: Some(CodingParams::new(2, 2)?),
      block_size: Some(BlockChoice::Fixed(block)),
      ..PublisherParams::default()
    },
    &work.path().join("recovery.key"),
  )?;
  let mut noise = vec![0; (12 << 20) + 5];
  blake3::Hasher::new().finalize_xof().fill(&mut noise);
  let file = work.path().join("noise.bin");
  fs::write(&file, &noise)?;
  let content = publisher.publisher().publish_file(
    catalog,
    &file,
    FileInfo {
      path: "noise.bin".into(),
      title: "Noise".into(),
      media_type: None,
      license: License::Spdx("CC0-1.0".into()),
      attribution: None,
      sources: vec![],
    },
  )?;
  publisher.upkeep().await?;

  let config = format!(
    "{NETWORK}seeds = [\"{}\"]\n\n[storage]\nquota = \"1 GiB\"\n\n[catalog.\"{catalog}\"]\n",
    publisher.network().invite()?
  );
  let mut holders = Vec::new();
  for n in 0..3 {
    holders.push(start(&format!("holder-{n}"), config.clone()).await?);
  }
  // The size of each distinct shard. Holders that do not know each other yet
  // may keep the same one, and copies of one shard do not rebuild a group.
  let mut held = BTreeMap::new();
  for _ in 0..MOST_ROUNDS {
    for upkeep in n0_future::join_all(holders.iter().map(Node::upkeep)).await {
      upkeep?;
    }
    held = BTreeMap::new();
    for holder in &holders {
      for id in holder.store().shards_of(content)? {
        let shard = holder.store().get_shard(id)?.ok_or("a shard is gone")?;
        held.insert((id.group, id.index), shard.len());
      }
    }
    let of_group = |group| held.keys().filter(|(g, _)| *g == group).count();
    if of_group(0) >= 3 && of_group(1) >= 3 {
      break;
    }
  }
  // Two groups: a full one of 8 MiB, and the rest of the file.
  let lengths = |group: u32| -> Vec<usize> {
    let shards = held.iter().filter(|((g, _), _)| *g == group);
    shards.map(|(_, length)| *length).collect()
  };
  assert_eq!(lengths(0), [4 << 20; 3]);
  assert_eq!(lengths(1), [(2 << 20) + 4; 3]);

  publisher.shutdown().await?;
  let reader = &holders[0];
  let out: &Path = &work.path().join("read.bin");
  reader.read(content, out).await?;
  assert!(fs::read(out)? == noise, "the read differs from the file");
  for holder in holders {
    holder.shutdown().await?;
  }
  Ok(())
}
