//! Shards rebuilt from a BitTorrent swarm of one local seeder, reached
//! without the DHT, and an identifier for a path the torrent lacks refused.

use std::error::Error;
use std::fs;
use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::Arc;

use kimquy_bittorrent::{BitTorrentOptions, BitTorrentSource};
use kimquy_content::{CodecChoice, CompressionOptions};
use kimquy_erasure::{CodingParams, EncodeOptions, LayoutRecord, ShardId, ShardSink, encode_file};
use kimquy_sources::{Source, group_shards};
use librqbit::spawn_utils::BlockingSpawner;
use librqbit::{
  AddTorrent, AddTorrentOptions, CreateTorrentOptions, ListenerOptions, Session, SessionOptions,
  create_torrent,
};

type TestResult = Result<(), Box<dyn Error>>;
type Shards = Vec<Vec<u8>>;

struct Keep(Vec<(ShardId, Vec<u8>)>);

impl ShardSink for Keep {
  fn put(&mut self, id: ShardId, shard: &[u8]) -> std::io::Result<()> {
    self.0.push((id, shard.to_vec()));
    Ok(())
  }
}

fn encode(file: &Path, stored: &Path) -> Result<(LayoutRecord, Shards), Box<dyn Error>> {
  let mut keep = Keep(Vec::new());
  let options = EncodeOptions {
    coding: CodingParams::new(4, 4)?,
    compression: CompressionOptions {
      choice: CodecChoice::None,
      ..CompressionOptions::default()
    },
  };
  let encoded = encode_file(file, stored, &options, &mut keep)?;
  let second = keep
    .0
    .into_iter()
    .filter(|(id, _)| id.group == 1)
    .map(|(_, s)| s)
    .collect();
  Ok((encoded.layout, second))
}

#[tokio::test(flavor = "multi_thread")]
async fn shards_from_a_swarm_match_the_layout() -> TestResult {
  let seed = tempfile::tempdir()?;
  let work = tempfile::tempdir()?;
  let mut noise = vec![0; 5 * 1024 * 1024 + 77];
  blake3::Hasher::new().finalize_xof().fill(&mut noise);
  let path = seed.path().join("noise.bin");
  fs::write(&path, &noise)?;
  let (layout, expected) = encode(&path, &work.path().join("noise.stored"))?;

  let torrent = create_torrent(
    &path,
    CreateTorrentOptions {
      piece_length: Some(1 << 20),
      ..Default::default()
    },
    &BlockingSpawner::new(1),
  )
  .await
  .map_err(|e| e.to_string())?;
  let infohash = torrent.info_hash().as_string();
  let seeder = Session::new_with_opts(
    seed.path().into(),
    SessionOptions {
      dht: None,
      persistence: None,
      listen: Some(ListenerOptions {
        listen_addr: (Ipv4Addr::LOCALHOST, 0).into(),
        ..Default::default()
      }),
      ..Default::default()
    },
  )
  .await
  .map_err(|e| e.to_string())?;
  seeder
    .add_torrent(
      AddTorrent::from_bytes(torrent.as_bytes().map_err(|e| e.to_string())?),
      Some(AddTorrentOptions {
        output_folder: Some(seed.path().to_string_lossy().into_owned()),
        overwrite: true,
        ..Default::default()
      }),
    )
    .await
    .map_err(|e| e.to_string())?
    .into_handle()
    .ok_or("no seeding handle")?
    .wait_until_completed()
    .await
    .map_err(|e| e.to_string())?;
  let peer = seeder.listen_addr().ok_or("the seeder does not listen")?;

  let source = Arc::new(BitTorrentSource::new(
    BitTorrentOptions {
      folder: work.path().join("bittorrent"),
      dht: false,
      peers: vec![peer],
    },
    tokio::runtime::Handle::current(),
  ));
  let scratch = work.path().join("scratch");
  let folder = work.path().join("bittorrent");
  let (length, shards, missing) = tokio::task::spawn_blocking(move || {
    (
      source.length(&infohash),
      group_shards(source.as_ref(), &infohash, &layout, 1, &scratch),
      source.length(&format!("{infohash}/other.bin")),
    )
  })
  .await?;
  assert_eq!(length?, noise.len() as u64);
  assert_eq!(shards?, expected);
  assert!(missing.is_err());
  assert!(
    fs::read_dir(&folder)?.next().is_none(),
    "downloaded pieces are removed after the read"
  );
  seeder.stop().await;
  Ok(())
}
