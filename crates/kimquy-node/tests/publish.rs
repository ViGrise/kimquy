//! Files published on one node are listed, read and removed on another.

mod common;

use std::error::Error;
use std::fs;

use common::view;
use kimquy_catalog::{Jurisdictions, License, RemovalReason};
use kimquy_erasure::{LayoutRecord, ShardId};
use kimquy_node::{FileInfo, Node, NodeConfig};

type TestResult = Result<(), Box<dyn Error>>;

#[tokio::test(flavor = "multi_thread")]
async fn a_published_file_is_listed_and_read_on_a_subscriber() -> TestResult {
  let publisher_folder = tempfile::tempdir()?;
  let subscriber_folder = tempfile::tempdir()?;
  let offline = tempfile::tempdir()?;
  let originals = tempfile::tempdir()?;

  let publisher = Node::start(
    publisher_folder.path(),
    NodeConfig::parse("[network]\nbind = \"127.0.0.1:0\"\n\n[storage]\nquota = \"1 GiB\"\n")?,
  )
  .await?;
  let recovery = offline.path().join("recovery.key");
  let catalog = publisher.create_catalog("Truyện cổ", "takedown@example.org", &recovery)?;
  assert_eq!(fs::read(&recovery)?.len(), 32);
  assert!(
    publisher
      .create_catalog("Again", "x@example.org", &recovery)
      .is_err(),
    "a recovery key is never overwritten"
  );

  let poem = originals.path().join("kieu.txt");
  fs::write(&poem, "Trăm năm trong cõi người ta,\n".repeat(20_000))?;
  let poem_id = publisher.publish_file(
    catalog,
    &poem,
    FileInfo {
      path: "tho/kieu.txt".into(),
      title: "Truyện Kiều".into(),
      media_type: None,
      license: License::PublicDomain {
        basis: "author died 1820".into(),
        jurisdictions: Jurisdictions::everywhere(),
      },
      attribution: None,
    },
  )?;
  let image = originals.path().join("map.png");
  fs::write(
    &image,
    (0..3_000_000u32)
      .map(|n| (n.wrapping_mul(2_654_435_761) >> 24) as u8)
      .collect::<Vec<_>>(),
  )?;
  publisher.publish_file(
    catalog,
    &image,
    FileInfo {
      path: "hinh/map.png".into(),
      title: "Map".into(),
      media_type: None,
      license: License::Spdx("CC-BY-4.0".into()),
      attribution: Some("Example Library".into()),
    },
  )?;
  publisher.upkeep().await?;

  let subscriber = Node::start(
    subscriber_folder.path(),
    NodeConfig::parse(&format!(
      "[network]\nbind = \"127.0.0.1:0\"\nseeds = [\"{}\"]\n\n[catalog.\"{catalog}\"]\n",
      publisher.network().invite()?
    ))?,
  )
  .await?;
  subscriber.upkeep().await?;
  let listed = view(subscriber.catalogs(), &catalog)?;
  assert_eq!(listed.len(), 2);
  let poem_record = &listed.get(&poem_id.0).ok_or("poem not listed")?.entry;
  assert_eq!(poem_record.media_type, "text/plain");
  assert_eq!(poem_record.size, fs::metadata(&poem)?.len());

  // Read the poem's layout and two shards from the publisher, and check them.
  let peer = subscriber
    .network()
    .connect(publisher.network().addr())
    .await?;
  let layout = LayoutRecord::decode(
    &peer
      .object(&poem_record.layout_id.0)
      .await?
      .ok_or("no layout")?,
  )?;
  assert_eq!(layout.content_id(), poem_id);
  for index in [0u16, 35] {
    let shard = peer
      .shard(ShardId {
        content_id: poem_id,
        group: 0,
        index,
      })
      .await?
      .ok_or("no shard")?;
    assert_eq!(
      Some(blake3::hash(&shard).as_bytes()),
      layout.shard_hash(0, usize::from(index))
    );
  }

  publisher.unpublish_file(catalog, poem_id, RemovalReason::Error, None)?;
  publisher.upkeep().await?;
  subscriber.upkeep().await?;
  let listed = view(subscriber.catalogs(), &catalog)?;
  assert_eq!(listed.len(), 1);
  assert!(listed.get(&poem_id.0).is_none());

  subscriber.shutdown().await?;
  publisher.shutdown().await?;
  Ok(())
}
