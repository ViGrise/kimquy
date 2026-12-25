//! A catalog's status: where each holder is counted, checked against what
//! it declares, and the files below their durability target.

mod common;

use std::error::Error;
use std::fs;
use std::net::Ipv4Addr;

use common::mmdb::{asn, country, database};
use kimquy_catalog::{License, PublisherParams};
use kimquy_erasure::CodingParams;
use kimquy_net::Route;
use kimquy_node::locate::Location;
use kimquy_node::{FileInfo, HolderStanding, Node, NodeConfig};

type TestResult = Result<(), Box<dyn Error>>;

#[tokio::test(flavor = "multi_thread")]
async fn a_holder_that_declares_nothing_is_counted_where_it_is_seen() -> TestResult {
  let work = tempfile::tempdir()?;
  let loopback = Ipv4Addr::new(127, 0, 0, 0);
  let countries = work.path().join("country.mmdb");
  let networks = work.path().join("asn.mmdb");
  fs::write(
    &countries,
    database("DBIP-Country-Lite", &[(loopback, 8, country("VN"))]),
  )?;
  fs::write(
    &networks,
    database("DBIP-ASN-Lite", &[(loopback, 8, asn(64500))]),
  )?;
  let vietnam = Location {
    country: Some("VN".into()),
    network: Some("AS64500".into()),
  };

  let publisher_folder = tempfile::tempdir()?;
  let publisher = Node::start(
    publisher_folder.path(),
    NodeConfig::parse(&format!(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n\n[storage]\nquota = \"1 GiB\"\n\n[ip_data]\ncountry_file = {countries:?}\nnetwork_file = {networks:?}\n"
    ))?,
  )
  .await?;
  let catalog = publisher.publisher().create_catalog(
    "Ca dao",
    "takedown@example.org",
    PublisherParams {
      coding: Some(CodingParams::new(2, 2)?),
      ..PublisherParams::default()
    },
    &work.path().join("recovery.key"),
  )?;
  let path = work.path().join("ca-dao.txt");
  fs::write(&path, "Công cha như núi Thái Sơn.\n".repeat(10_000))?;
  publisher.publisher().publish_file(
    catalog,
    &path,
    FileInfo {
      path: "ca-dao.txt".into(),
      title: "Ca dao".into(),
      media_type: None,
      license: License::Spdx("CC0-1.0".into()),
      attribution: None,
      sources: vec![],
    },
  )?;
  publisher.upkeep().await?;

  // A holder without IP data declares no country or network.
  let holder_folder = tempfile::tempdir()?;
  let holder = Node::start(
    holder_folder.path(),
    NodeConfig::parse(&format!(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\nseeds = [\"{}\"]\n\n[catalog.\"{catalog}\"]\nstorage.quota = \"1 GiB\"\n",
      publisher.network().invite()?
    ))?,
  )
  .await?;
  holder.upkeep().await?;
  publisher.upkeep().await?;

  let status = publisher.status(catalog).await?;
  let own = &status.holders[0];
  assert_eq!(own.public_key, publisher.network().public_key());
  assert_eq!(own.counted, vietnam);
  let other = status
    .holders
    .iter()
    .find(|h| h.public_key == holder.network().public_key())
    .ok_or("the holder is missing")?;
  assert_eq!(other.declared, Location::default());
  assert_eq!(other.counted, vietnam, "{other:?}");
  assert!(other.answered);
  assert_ne!(other.standing, HolderStanding::Lost);
  assert_eq!((status.files, status.checked()), (1, 1));
  assert_eq!(status.spread.unknown.count, 0);
  assert_eq!(
    other.route,
    Some(Route::Direct(Ipv4Addr::LOCALHOST.into())),
    "{other:?}"
  );

  // A follower that audits no holder counts no shard as live.
  let follower_folder = tempfile::tempdir()?;
  let follower = Node::start(
    follower_folder.path(),
    NodeConfig::parse(&format!(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\nseeds = [\"{}\"]\n\n[catalog.\"{catalog}\"]\nstorage.quota = 0\naudits.enabled = false\n",
      publisher.network().invite()?
    ))?,
  )
  .await?;
  follower.upkeep().await?;
  let status = follower.status(catalog).await?;
  assert_eq!(status.below_target, 1);
  let file = &status.listed[0];
  assert_eq!((file.path.as_str(), file.fewest_live), ("ca-dao.txt", 0));
  assert!(file.below_target >= 1 && file.target >= 1, "{file:?}");

  follower.shutdown().await?;
  holder.shutdown().await?;
  publisher.shutdown().await?;
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_publisher_without_enough_holders_is_alerted_once_a_day() -> TestResult {
  let work = tempfile::tempdir()?;
  let folder = tempfile::tempdir()?;
  let publisher = Node::start(
    folder.path(),
    NodeConfig::parse(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n\n[storage]\nquota = \"1 GiB\"\n",
    )?,
  )
  .await?;
  let catalog = publisher.publisher().create_catalog(
    "Ca dao",
    "takedown@example.org",
    PublisherParams {
      coding: Some(CodingParams::new(2, 2)?),
      ..PublisherParams::default()
    },
    &work.path().join("recovery.key"),
  )?;
  let path = work.path().join("ca-dao.txt");
  fs::write(&path, "Gần mực thì đen, gần đèn thì sáng.\n".repeat(5_000))?;
  publisher.publisher().publish_file(
    catalog,
    &path,
    FileInfo {
      path: "ca-dao.txt".into(),
      title: "Ca dao".into(),
      media_type: None,
      license: License::Spdx("CC0-1.0".into()),
      attribution: None,
      sources: vec![],
    },
  )?;
  // The publisher's whole file holds every shard, but on one node.
  let first = publisher.upkeep().await?;
  let alert = first
    .alerts
    .iter()
    .find(|a| a.catalog == catalog)
    .ok_or("no alert")?;
  assert_eq!((alert.holders, alert.needed), (1, 4), "{alert:?}");
  // It holds all it can, so nothing is below target, and still one more
  // loss ends the file.
  let status = publisher.status(catalog).await?;
  assert_eq!((status.below_target, status.spread.critical.count), (0, 1));
  assert!(publisher.upkeep().await?.alerts.is_empty());
  let weak = publisher.overview()?.weak;
  assert_eq!(
    weak,
    std::slice::from_ref(alert),
    "the interface tells of it until it ends"
  );
  publisher.shutdown().await?;

  // Options of its own, such as space, leave the catalog this node's.
  let config = format!(
    "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n\n[catalog.\"{catalog}\"]\nstorage.quota = \"1 GiB\"\n"
  );
  let publisher = Node::start(folder.path(), NodeConfig::parse(&config)?).await?;
  let alerts = publisher.upkeep().await?.alerts;
  assert!(alerts.iter().any(|a| a.catalog == catalog), "{alerts:?}");
  publisher.shutdown().await?;
  Ok(())
}
