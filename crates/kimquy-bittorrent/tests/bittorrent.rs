//! A file seeded from where it is and read as shards from a swarm of that
//! one local seeder, reached without the DHT, and an identifier for a path
//! the torrent lacks refused.

use std::error::Error;
use std::fs;
use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::Arc;

use kimquy_bittorrent::{BitTorrentClient, BitTorrentOptions, BitTorrentSource, torrent_of_file};
use kimquy_content::{BlockSize, CodecChoice, CompressionOptions};
use kimquy_erasure::{CodingParams, EncodeOptions, LayoutRecord, ShardId, ShardSink, encode_file};
use kimquy_sources::{Source, group_shards};
use librqbit::spawn_utils::BlockingSpawner;
use librqbit::{CreateTorrentOptions, create_torrent};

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
    block_size: None,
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
async fn a_seeded_file_is_read_from_the_swarm_as_shards() -> TestResult {
  let seed = tempfile::tempdir()?;
  let work = tempfile::tempdir()?;
  let mut noise = vec![0; 5 * 1024 * 1024 + 77];
  blake3::Hasher::new().finalize_xof().fill(&mut noise);
  let path = seed.path().join("noise.bin");
  fs::write(&path, &noise)?;
  let (layout, expected) = encode(&path, &work.path().join("noise.stored"))?;

  // The torrent a publisher creates is the one any BitTorrent tool makes
  // from the same file, name and piece length.
  let torrent = torrent_of_file(&path, "noise.bin", BlockSize::MIN)?;
  let reference = create_torrent(
    &path,
    CreateTorrentOptions {
      name: Some("noise.bin"),
      piece_length: Some(BlockSize::MIN.bytes() as u32),
      ..Default::default()
    },
    &BlockingSpawner::new(1),
  )
  .await
  .map_err(|e| e.to_string())?;
  let infohash = torrent.btih();
  assert_eq!(infohash, reference.info_hash().as_string());

  let seeder = BitTorrentClient::new(
    BitTorrentOptions {
      folder: seed.path().join("client"),
      dht: false,
      peers: vec![],
      listen: Some((Ipv4Addr::LOCALHOST, 0).into()),
      upload_rate: 0,
      download_rate: 0,
    },
    tokio::runtime::Handle::current(),
  );
  seeder.seed(&torrent, &path).await?;
  let peer = seeder.listen_addr().ok_or("the seeder does not listen")?;

  let source = Arc::new(BitTorrentSource::new(Arc::new(BitTorrentClient::new(
    BitTorrentOptions {
      folder: work.path().join("bittorrent"),
      dht: false,
      peers: vec![peer],
      listen: None,
      upload_rate: 0,
      download_rate: 0,
    },
    tokio::runtime::Handle::current(),
  ))));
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
  seeder.stop_seeding(torrent.infohash).await?;
  assert_eq!(fs::read(&path)?, noise, "seeding never changes the file");
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_reads_the_rest_of_a_torrent_it_seeds_pieces_of() -> TestResult {
  reads_the_rest(BlockSize::MIN).await?;
  reads_the_rest(BlockSize::new(4 << 20).ok_or("no such block")?).await
}

async fn reads_the_rest(piece_size: BlockSize) -> TestResult {
  let work = tempfile::tempdir()?;
  let mut noise = vec![0; 3 * piece_size.bytes() + 77];
  blake3::Hasher::new().finalize_xof().fill(&mut noise);
  let path = work.path().join("noise.bin");
  fs::write(&path, &noise)?;
  let torrent = torrent_of_file(&path, "noise.bin", piece_size)?;
  let client = |name: &str, peers| {
    Arc::new(BitTorrentClient::new(
      BitTorrentOptions {
        folder: work.path().join(name),
        dht: false,
        peers,
        listen: Some((Ipv4Addr::LOCALHOST, 0).into()),
        upload_rate: 0,
        download_rate: 0,
      },
      tokio::runtime::Handle::current(),
    ))
  };
  let whole = client("whole", vec![]);
  whole.seed(&torrent, &path).await?;
  let peer = whole.listen_addr().ok_or("the seeder does not listen")?;

  let holder = client("holder", vec![peer]);
  let first = noise[..piece_size.bytes()].to_vec();
  holder
    .seed_pieces(&torrent, [0].into(), Arc::new(move |_| Ok(first.clone())))
    .await?;
  let source = BitTorrentSource::new(holder);
  let btih = torrent.btih();
  let length = noise.len() as u64;
  let read = tokio::task::spawn_blocking(move || {
    let mut out = Vec::new();
    source.read(&btih, 0..length, &mut out).map(|()| out)
  })
  .await??;
  assert!(read == noise, "the read differs from the file");
  Ok(())
}
