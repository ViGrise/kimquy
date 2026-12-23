//! Two nodes started from configuration files: one publishes a catalog, the
//! other subscribes to it metadata-only, and both keep their identity
//! across restarts.

mod common;

use std::error::Error;
use std::time::Duration;

use common::{Publisher, record, view};
use kimquy_node::{Node, NodeConfig};

type TestResult = Result<(), Box<dyn Error>>;

#[tokio::test(flavor = "multi_thread")]
async fn a_subscriber_started_from_its_configuration_follows_a_published_catalog() -> TestResult {
  let publisher_folder = tempfile::tempdir()?;
  let subscriber_folder = tempfile::tempdir()?;

  let publisher_config = NodeConfig::parse(
    "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n\n[storage]\nquota = \"1 GiB\"\n",
  )?;
  let publisher = Node::start(publisher_folder.path(), publisher_config).await?;
  let mut catalog = Publisher::new()?;
  for n in 0..50 {
    catalog.branch.add(record(n, 100))?;
  }
  catalog.own(publisher_folder.path())?;
  catalog.commit(publisher.catalogs(), 1)?;
  let upkeep = publisher.upkeep().await?;
  assert_eq!(upkeep.announced, vec![catalog.id]);

  let invite = publisher.network().invite()?;
  let subscriber_config = NodeConfig::parse(&format!(
    "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\nseeds = [\"{invite}\"]\n\n[catalog.\"{}\"]\nstorage.quota = 0\n",
    catalog.id
  ))?;
  let subscriber = Node::start(subscriber_folder.path(), subscriber_config.clone()).await?;
  let key = subscriber.network().public_key();
  let upkeep = subscriber.upkeep().await?;
  assert_eq!(
    upkeep.synced,
    vec![catalog.id],
    "failed: {:?}",
    upkeep.failed
  );
  assert!(
    upkeep.announced.is_empty(),
    "a metadata-only subscriber is no holder"
  );
  assert_eq!(
    view(subscriber.catalogs(), &catalog.id)?,
    view(publisher.catalogs(), &catalog.id)?
  );
  subscriber.shutdown().await?;

  // Restarted, the subscriber keeps its key and finds peers from its cache.
  let restarted = Node::start(subscriber_folder.path(), subscriber_config).await?;
  assert_eq!(restarted.network().public_key(), key);
  assert!(restarted.network().dht().contacts() >= 1);

  let stop = tokio::time::sleep(Duration::from_millis(200));
  restarted
    .run_until(Duration::from_secs(3600), stop, |_| {})
    .await?;
  publisher.shutdown().await?;
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_that_starts_before_its_seed_joins_once_the_seed_is_back() -> TestResult {
  let folder = tempfile::tempdir()?;
  let seed = Node::start(
    folder.path(),
    NodeConfig::parse("[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n")?,
  )
  .await?;
  let invite = seed.network().invite()?;
  let addr = *seed
    .network()
    .addr()
    .ip_addrs()
    .next()
    .ok_or("the seed has no address")?;
  seed.shutdown().await?;

  let early_folder = tempfile::tempdir()?;
  let early = Node::start(
    early_folder.path(),
    NodeConfig::parse(&format!(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\nseeds = [\"{invite}\"]\n"
    ))?,
  )
  .await?;
  assert!(early.network().dht().snapshot().is_empty());
  let seed = Node::start(
    folder.path(),
    NodeConfig::parse(&format!(
      "[network]\npublic_network = false\nbind = \"{addr}\"\n"
    ))?,
  )
  .await?;
  early.upkeep().await?;
  assert_eq!(early.network().dht().snapshot().len(), 1);

  early.shutdown().await?;
  seed.shutdown().await?;
  Ok(())
}
