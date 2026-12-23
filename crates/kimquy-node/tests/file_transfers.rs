//! A node says what it moves: the reader of a file sees its progress and the
//! holder it comes from, and the holder sees who fetches it.

use std::error::Error;
use std::fs;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use kimquy_catalog::{License, PublisherParams};
use kimquy_erasure::CodingParams;
use kimquy_node::{ControlClient, FileInfo, Flow, Node, NodeConfig, PeerId, Reply, Request, Route};

type TestResult = Result<(), Box<dyn Error>>;

#[tokio::test(flavor = "multi_thread")]
async fn both_ends_of_a_read_show_it_while_it_runs() -> TestResult {
  let work = tempfile::tempdir()?;
  let publisher_folder = tempfile::tempdir()?;
  // 12 MiB at 4 MiB/s leave time to look.
  let publisher = Node::start(
    publisher_folder.path(),
    NodeConfig::parse(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n\n[serve]\nupload_rate = \"4 MiB\"\n",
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
  // Bytes that do not compress, so the file is stored as it is.
  let mut bytes = vec![0; 12 << 20];
  blake3::Hasher::new().finalize_xof().fill(&mut bytes);
  let path = work.path().join("ca-dao.bin");
  fs::write(&path, &bytes)?;
  let content = publisher.publisher().publish_file(
    catalog,
    &path,
    FileInfo {
      path: "audio/ca-dao.bin".into(),
      title: "Ca dao".into(),
      media_type: None,
      license: License::Spdx("CC0-1.0".into()),
      attribution: None,
      sources: vec![],
    },
  )?;
  publisher.upkeep().await?;

  let reader_folder = tempfile::tempdir()?;
  let reader = Node::start(
    reader_folder.path(),
    NodeConfig::parse(&format!(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\nseeds = [\"{}\"]\n\n[cache]\nread_ahead = \"4 MiB\"\n\n[catalog.\"{catalog}\"]\nstorage.quota = 0\n",
      publisher.network().invite()?
    ))?,
  )
  .await?;
  reader.upkeep().await?;
  assert!(reader.file_transfers(None)?.is_empty());

  let reader = Arc::new(reader);
  let out = work.path().join("read.bin");
  let reading = tokio::spawn({
    let (reader, out) = (Arc::clone(&reader), out.clone());
    async move { reader.read(content, &out).await }
  });
  let mut halfway = None;
  while !reading.is_finished() {
    tokio::time::sleep(Duration::from_millis(20)).await;
    let details = reader.file_transfer(content, Flow::Reading)?;
    if let Some(details) = details
      && details
        .transfer
        .groups
        .is_some_and(|(done, all)| done > 0 && done < all)
      && !details.peers.is_empty()
    {
      halfway = Some(details);
      break;
    }
  }
  let halfway = halfway.ok_or("the read was never seen under way")?;
  assert_eq!(
    halfway.transfer.listed,
    Some((catalog, "audio/ca-dao.bin".into(), 12 << 20))
  );
  assert!(halfway.transfer.down > 0, "{halfway:?}");
  assert_eq!(halfway.transfer.groups.map(|(_, all)| all), Some(6));
  assert!(halfway.cells.contains(&100) && halfway.cells.contains(&0));
  let holder = &halfway.peers[0];
  assert_eq!(holder.public_key, Some(publisher.network().public_key()));
  let loopback = Some(Route::Direct(Ipv4Addr::LOCALHOST.into()));
  assert_eq!(holder.route, loopback);
  let publisher_id = PeerId::Node(publisher.network().public_key());
  assert_eq!(reader.file_transfers(Some(publisher_id))?.len(), 1);
  assert!(
    reader
      .file_transfers(Some(PeerId::Node([9; 32])))?
      .is_empty()
  );
  let map = reader.network_map().await;
  let [node] = &map.nodes[..] else {
    return Err(format!("{map:?}").into());
  };
  assert_eq!((node.id, node.contact, node.files), (publisher_id, true, 1));
  assert!(node.down > 0, "{node:?}");
  reading.await??;
  assert_eq!(fs::read(&out)?, bytes);

  // The holder is asked over the control channel, as the app asks it.
  let folder = publisher_folder.path().to_path_buf();
  let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
  let running = tokio::spawn(publisher.run_until(
    Duration::from_secs(3600),
    async {
      let _ = stopped.await;
    },
    |_| {},
  ));
  let ask = |request: Request| {
    let folder = folder.clone();
    tokio::task::spawn_blocking(move || {
      for _ in 0..100 {
        if let Some(node) = ControlClient::connect(&folder)? {
          return node.send(&request);
        }
        std::thread::sleep(Duration::from_millis(20));
      }
      Err(kimquy_node::NodeError::Unavailable("no node".into()))
    })
  };
  let Reply::FileTransfers(serving) = ask(Request::FileTransfers { with: None }).await?? else {
    return Err("no list of transfers".into());
  };
  let [file] = &serving[..] else {
    return Err(format!("{serving:?}").into());
  };
  assert_eq!((file.flow, file.content), (Flow::Serving, content));
  // The holder cannot know how much of the file the reader has.
  assert_eq!((file.groups, file.sent), (None, 12 << 20));
  let flow = Flow::Serving;
  let Reply::FileTransfer(Some(details)) = ask(Request::FileTransfer { content, flow }).await??
  else {
    return Err("no details of the transfer".into());
  };
  assert_eq!(details.peers.len(), 1);
  assert_eq!(
    details.peers[0].public_key,
    Some(reader.network().public_key())
  );
  assert_eq!(details.peers[0].route, loopback);
  let Reply::NetworkMap(map) = ask(Request::NetworkMap).await?? else {
    return Err("no map".into());
  };
  let reader_id = PeerId::Node(reader.network().public_key());
  let served = map.nodes.iter().find(|node| node.id == reader_id);
  assert_eq!(served.map(|node| node.files), Some(1), "{map:?}");
  let _ = stop.send(());
  running.await??;
  Arc::into_inner(reader)
    .ok_or("the reader is still in use")?
    .shutdown()
    .await?;
  Ok(())
}
