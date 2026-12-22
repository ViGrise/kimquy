//! A holder stays listed in the DHT while a replication round takes longer
//! than the time between rounds.

use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use kimquy_catalog::{License, PublisherParams};
use kimquy_erasure::CodingParams;
use kimquy_node::{FileInfo, Node, NodeConfig};

const NETWORK: &str = "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n";

#[tokio::test(flavor = "multi_thread")]
async fn a_holder_renews_its_record_during_a_long_round() -> Result<(), Box<dyn Error>> {
  let work = tempfile::tempdir()?;
  let publisher = Node::start(&work.path().join("publisher"), NodeConfig::parse(NETWORK)?).await?;
  let catalog = publisher.publisher().create_catalog(
    "Thư viện",
    "takedown@example.org",
    PublisherParams {
      coding: Some(CodingParams::new(2, 2)?),
      ..PublisherParams::default()
    },
    &work.path().join("recovery.key"),
  )?;
  let file = work.path().join("noise.bin");
  let mut bytes = vec![0; 1 << 20];
  blake3::Hasher::new().finalize_xof().fill(&mut bytes);
  std::fs::write(&file, &bytes)?;
  publisher.publisher().publish_file(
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

  // One shard of 512 KiB at this rate keeps a round busy for ten seconds.
  let holder = Node::start(
    &work.path().join("holder"),
    NodeConfig::parse(&format!(
      "{NETWORK}seeds = [\"{}\"]\n\n[storage]\nquota = \"1 GiB\"\n\n[healing]\nbandwidth = \"51 KiB\"\n\n[catalog.\"{catalog}\"]\n",
      publisher.network().invite()?
    ))?,
  )
  .await?;
  let key = holder.network().public_key();
  let rounds = Arc::new(AtomicUsize::new(0));
  let finished = Arc::clone(&rounds);
  let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
  let running = tokio::spawn(holder.run_until(
    Duration::from_secs(1),
    async {
      let _ = stopped.await;
    },
    move |_| {
      finished.fetch_add(1, Ordering::SeqCst);
    },
  ));

  let mut first = None;
  let mut renewed = false;
  let began = Instant::now();
  while rounds.load(Ordering::SeqCst) == 0 && !renewed && began.elapsed() < Duration::from_secs(60)
  {
    let holders = publisher.network().dht().holders(catalog.0).await;
    if let Some(record) = holders.iter().find(|record| record.public_key == key) {
      renewed = record.time > *first.get_or_insert(record.time);
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
  }
  assert!(first.is_some(), "the holder never announced itself");
  assert!(renewed, "the round ended before the record was renewed");
  let _ = stop.send(());
  running.await??;
  publisher.shutdown().await?;
  Ok(())
}
