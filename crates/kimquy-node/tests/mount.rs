//! A node that holds nothing of a catalog mounts it and reads its files,
//! compressed and not, from another node while it runs.

use std::error::Error;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

use kimquy_catalog::{License, PublisherParams};
use kimquy_erasure::CodingParams;
use kimquy_node::{ControlClient, FileInfo, Node, NodeConfig, Reply, Request};

type Failure = Box<dyn Error + Send + Sync>;

/// Whether this system mounts without another program installed.
fn mounts_here() -> bool {
  if cfg!(target_os = "linux") {
    return Path::new("/dev/fuse").exists();
  }
  let version = std::process::Command::new("sw_vers")
    .arg("-productVersion")
    .output();
  cfg!(target_os = "macos")
    && version.is_ok_and(|output| {
      String::from_utf8_lossy(&output.stdout)
        .split('.')
        .next()
        .and_then(|major| major.parse::<u32>().ok())
        .is_some_and(|major| major >= 27)
    })
}

fn send(store: &Path, request: Request) -> Result<Reply, Failure> {
  let client = ControlClient::connect(store)?.ok_or("no node runs on the store")?;
  Ok(client.send(&request)?)
}

/// What a person does with the mounted folder, from outside the node.
fn browse(store: &Path, folder: &Path, text: &[u8], noise: &[u8]) -> Result<(), Failure> {
  send(
    store,
    Request::Mount {
      folder: folder.to_path_buf(),
    },
  )?;
  let catalog = folder.join("Thư viện");
  assert!(fs::read(catalog.join("docs/numbers.txt"))? == text);
  let mut file = File::open(catalog.join("noise.bin"))?;
  assert_eq!(file.metadata()?.len(), noise.len() as u64);
  let at = noise.len() - 3_000_000;
  file.seek(SeekFrom::Start(at as u64))?;
  let mut end = Vec::new();
  file.read_to_end(&mut end)?;
  assert!(end == noise[at..]);
  drop(file);

  assert!(
    fs::write(catalog.join("new.txt"), "x").is_err(),
    "read-only"
  );
  assert!(fs::remove_file(catalog.join("noise.bin")).is_err());

  send(
    store,
    Request::Unmount {
      folder: folder.to_path_buf(),
    },
  )?;
  assert!(fs::read_dir(folder)?.next().is_none());
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mounted_catalog_reads_like_a_folder_of_files() -> Result<(), Failure> {
  if !mounts_here() {
    eprintln!("skipped: this system cannot mount");
    return Ok(());
  }
  let work = tempfile::tempdir()?;
  let publisher_folder = tempfile::tempdir()?;
  let publisher = Node::start(
    publisher_folder.path(),
    NodeConfig::parse(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n\n[storage]\nquota = \"1 GiB\"\n",
    )?,
  )
  .await?;
  let catalog = publisher.publisher().create_catalog(
    "Thư viện",
    "takedown@example.org",
    PublisherParams {
      coding: Some(CodingParams::new(2, 2)?),
      ..PublisherParams::default()
    },
    &work.path().join("recovery.key"),
  )?;
  let text: Vec<u8> = (0..250_000)
    .flat_map(|n: u32| format!("{n}\n").into_bytes())
    .collect();
  let mut noise = vec![0; 5 * 1024 * 1024 + 77];
  blake3::Hasher::new().finalize_xof().fill(&mut noise);
  for (path, bytes) in [("docs/numbers.txt", &text), ("noise.bin", &noise)] {
    let file = work.path().join("file");
    fs::write(&file, bytes)?;
    publisher.publisher().publish_file(
      catalog,
      &file,
      FileInfo {
        path: path.into(),
        title: path.into(),
        media_type: None,
        license: License::Spdx("CC0-1.0".into()),
        attribution: None,
        sources: vec![],
      },
    )?;
  }
  publisher.upkeep().await?;

  let store = tempfile::tempdir()?;
  let reader = Node::start(
    store.path(),
    NodeConfig::parse(&format!(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\nseeds = [\"{}\"]\n\n[catalog.\"{catalog}\"]\nstorage.quota = 0\n",
      publisher.network().invite()?
    ))?,
  )
  .await?;
  let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
  let (round, mut rounds) = tokio::sync::mpsc::unbounded_channel();
  let running = tokio::spawn(reader.run_until(
    Duration::from_secs(600),
    async move {
      let _ = stopped.await;
    },
    move |_| {
      let _ = round.send(());
    },
  ));
  rounds.recv().await.ok_or("the node stopped")?;

  let folder = work.path().join("mounted");
  fs::create_dir(&folder)?;
  let browsed = tokio::task::spawn_blocking({
    let (store, folder) = (store.path().to_path_buf(), folder.clone());
    move || browse(&store, &folder, &text, &noise)
  })
  .await?;
  browsed?;

  // A node that stops unmounts what it mounted.
  let mounted = tokio::task::spawn_blocking({
    let (store, folder) = (store.path().to_path_buf(), folder.clone());
    move || send(&store, Request::Mount { folder })
  })
  .await?;
  mounted?;
  assert!(fs::read_dir(&folder)?.next().is_some());
  let _ = stop.send(());
  running.await??;
  assert!(fs::read_dir(&folder)?.next().is_none());
  publisher.shutdown().await?;
  Ok(())
}
