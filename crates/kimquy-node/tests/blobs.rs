//! A reader that will not wait for holders reads a file from the
//! iroh-blobs provider its record names, through the node's own endpoint.

use std::error::Error;
use std::fs;
use std::net::{Ipv4Addr, SocketAddr};

use iroh::endpoint::presets;
use iroh::protocol::Router;
use iroh::{Endpoint, RelayMode};
use iroh_blobs::store::mem::MemStore;
use iroh_blobs::ticket::BlobTicket;
use iroh_blobs::{BlobFormat, BlobsProtocol};
use kimquy_catalog::{License, PublisherParams, SourceRef};
use kimquy_erasure::CodingParams;
use kimquy_node::{FileInfo, Node, NodeConfig};

type TestResult = Result<(), Box<dyn Error>>;

#[tokio::test(flavor = "multi_thread")]
async fn a_reader_gets_a_file_from_an_iroh_blobs_provider() -> TestResult {
  let work = tempfile::tempdir()?;
  let text = "Một cây làm chẳng nên non.\n".repeat(30_000).into_bytes();
  let path = work.path().join("ca-dao.txt");
  fs::write(&path, &text)?;

  let store = MemStore::new();
  let blob = store.add_slice(&text).with_tag().await?;
  let provider = Router::builder(
    Endpoint::builder(presets::Minimal)
      .relay_mode(RelayMode::Disabled)
      .clear_ip_transports()
      .bind_addr(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?
      .bind()
      .await?,
  )
  .accept(iroh_blobs::ALPN, BlobsProtocol::new(&store, None))
  .spawn();
  let ticket = BlobTicket::new(provider.endpoint().addr(), blob.hash, BlobFormat::Raw);

  let publisher_folder = tempfile::tempdir()?;
  let publisher = Node::start(
    publisher_folder.path(),
    NodeConfig::parse(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n\n[storage]\nquota = \"1 GiB\"\n",
    )?,
  )
  .await?;
  let catalog = publisher.publisher().create_catalog(
    "Ca dao",
    "takedown@example.org",
    PublisherParams {
      coding: Some(CodingParams::new(4, 4)?),
      ..PublisherParams::default()
    },
    &work.path().join("recovery.key"),
  )?;
  let content = publisher.publisher().publish_file(
    catalog,
    &path,
    FileInfo {
      path: "ca-dao.txt".into(),
      title: "Ca dao".into(),
      media_type: None,
      license: License::Spdx("CC0-1.0".into()),
      attribution: None,
      sources: vec![SourceRef {
        scheme: "iroh-blobs".into(),
        id: ticket.to_string(),
      }],
    },
  )?;
  publisher.upkeep().await?;

  let reader_folder = tempfile::tempdir()?;
  let reader = Node::start(
    reader_folder.path(),
    NodeConfig::parse(&format!(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\nseeds = [\"{}\"]\n\n[catalog.\"{catalog}\"]\nstorage.quota = 0\nsources.reader_wait = 0\nsources.reader_min_rate = \"1 TiB\"\n",
      publisher.network().invite()?
    ))?,
  )
  .await?;
  reader.upkeep().await?;
  let out = work.path().join("out.txt");
  let report = reader.read(content, &out).await?;
  assert_eq!(fs::read(&out)?, text);
  assert!(
    report.from_sources >= 1 && report.from_holders == 0,
    "{report:?}"
  );

  reader.shutdown().await?;
  publisher.shutdown().await?;
  provider.shutdown().await?;
  Ok(())
}
