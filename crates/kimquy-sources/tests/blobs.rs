//! Shards rebuilt from an iroh-blobs provider on the local machine, and a
//! ticket whose hash names other bytes refused.

use std::error::Error;
use std::fs;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::Arc;

use iroh::endpoint::presets;
use iroh::protocol::Router;
use iroh::{Endpoint, RelayMode};
use iroh_blobs::store::mem::MemStore;
use iroh_blobs::ticket::BlobTicket;
use iroh_blobs::{BlobFormat, BlobsProtocol};
use kimquy_content::{CodecChoice, CompressionOptions};
use kimquy_erasure::{CodingParams, EncodeOptions, LayoutRecord, ShardId, ShardSink, encode_file};
use kimquy_sources::{IrohBlobsSource, Source, SourceError, group_shards};

type TestResult = Result<(), Box<dyn Error>>;
type Shards = Vec<Vec<u8>>;

async fn endpoint() -> Result<Endpoint, Box<dyn Error>> {
  Ok(
    Endpoint::builder(presets::Minimal)
      .relay_mode(RelayMode::Disabled)
      .clear_ip_transports()
      .bind_addr(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?
      .bind()
      .await?,
  )
}

struct Keep(Vec<(ShardId, Vec<u8>)>);

impl ShardSink for Keep {
  fn put(&mut self, id: ShardId, shard: &[u8]) -> std::io::Result<()> {
    self.0.push((id, shard.to_vec()));
    Ok(())
  }
}

fn encode(file: &Path) -> Result<(LayoutRecord, Shards), Box<dyn Error>> {
  let mut keep = Keep(Vec::new());
  let options = EncodeOptions {
    coding: CodingParams::new(4, 4)?,
    block_size: None,
    compression: CompressionOptions {
      choice: CodecChoice::None,
      ..CompressionOptions::default()
    },
  };
  let encoded = encode_file(file, &file.with_extension("stored"), &options, &mut keep)?;
  let second = keep
    .0
    .into_iter()
    .filter(|(id, _)| id.group == 1)
    .map(|(_, s)| s)
    .collect();
  Ok((encoded.layout, second))
}

#[tokio::test(flavor = "multi_thread")]
async fn shards_from_an_iroh_blobs_provider_match_the_layout() -> TestResult {
  let folder = tempfile::tempdir()?;
  let mut noise = vec![0; 5 * 1024 * 1024 + 123];
  blake3::Hasher::new().finalize_xof().fill(&mut noise);
  let path = folder.path().join("noise.bin");
  fs::write(&path, &noise)?;
  let (layout, expected) = encode(&path)?;

  let store = MemStore::new();
  let file = store.add_slice(&noise).with_tag().await?;
  let other = store.add_slice(b"other bytes").with_tag().await?;
  let provider = Router::builder(endpoint().await?)
    .accept(iroh_blobs::ALPN, BlobsProtocol::new(&store, None))
    .spawn();
  let addr = provider.endpoint().addr();
  let ticket = BlobTicket::new(addr.clone(), file.hash, BlobFormat::Raw).to_string();
  let wrong = BlobTicket::new(addr, other.hash, BlobFormat::Raw).to_string();

  let client = endpoint().await?;
  let source = Arc::new(IrohBlobsSource::new(
    client.clone(),
    tokio::runtime::Handle::current(),
  ));
  let scratch = folder.path().join("scratch");
  let (length, shards, refused) = tokio::task::spawn_blocking(move || {
    (
      source.length(&ticket),
      group_shards(source.as_ref(), &ticket, &layout, 1, &scratch),
      group_shards(source.as_ref(), &wrong, &layout, 1, &scratch),
    )
  })
  .await?;
  assert_eq!(length?, noise.len() as u64);
  assert_eq!(shards?, expected);
  assert!(matches!(
    refused,
    Err(SourceError::Mismatch | SourceError::Unavailable(_))
  ));

  client.close().await;
  provider.shutdown().await?;
  Ok(())
}
