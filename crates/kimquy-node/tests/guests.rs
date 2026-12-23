//! A guest downloads a file that the node he asks does not keep.

use std::error::Error;
use std::fs;
use std::sync::Arc;
use std::time::Duration;

use kimquy_catalog::{License, PublisherParams};
use kimquy_erasure::CodingParams;
use kimquy_node::{FileInfo, GuestError, Node, NodeConfig};
use tokio::runtime::Handle;

type TestResult = Result<(), Box<dyn Error>>;

#[tokio::test(flavor = "multi_thread")]
async fn a_file_is_read_from_its_holders_for_a_guest_where_the_operator_allows() -> TestResult {
  let work = tempfile::tempdir()?;
  let network = "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n";
  let publisher = Node::start(
    &work.path().join("publisher"),
    NodeConfig::parse(&format!("{network}\n[storage]\nquota = \"1 GiB\"\n"))?,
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
  let mut files = Vec::new();
  for (name, license) in [
    ("open.txt", License::Spdx("CC0-1.0".into())),
    ("own.txt", License::OwnWork),
  ] {
    let text = format!("Bầu ơi thương lấy bí cùng, {name}.\n")
      .repeat(20_000)
      .into_bytes();
    let path = work.path().join(name);
    fs::write(&path, &text)?;
    let info = FileInfo {
      path: name.into(),
      title: name.into(),
      media_type: None,
      license,
      attribution: None,
      sources: vec![],
    };
    let content = publisher.publisher().publish_file(catalog, &path, info)?;
    files.push((content, text));
  }
  publisher.upkeep().await?;

  for (downloads, offered) in [("whole", false), ("all", true)] {
    let mut node = Node::start(
      &work.path().join(downloads),
      NodeConfig::parse(&format!(
        "{network}seeds = [\"{}\"]\n\n[catalog.\"{catalog}\"]\nstorage.quota = 0\nguest.show = true\nguest.downloads = \"{downloads}\"\n",
        publisher.network().invite()?
      ))?,
    )
    .await?;
    let guests = node.guests();
    node.upkeep().await?;
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let running = tokio::spawn(node.run_until(
      Duration::from_secs(3600),
      async {
        let _ = stopped.await;
      },
      |_| {},
    ));
    let asked = Arc::clone(&guests);
    let (open, text) = files[0].clone();
    let own = files[1].0;
    let looked = tokio::task::spawn_blocking(move || -> Result<(), String> {
      let runtime = Handle::current();
      while matches!(asked.catalogs(), Err(GuestError::Away)) {
        std::thread::sleep(Duration::from_millis(20));
      }
      let folder = asked.folder(catalog, "", 0).map_err(|e| e.to_string())?;
      let shown: Vec<(&str, bool)> = folder
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.offered))
        .collect();
      // Work under no open license is fetched for nobody.
      assert_eq!(shown, [("open.txt", offered), ("own.txt", false)]);
      assert!(matches!(
        asked.download(catalog, own, &runtime),
        Err(GuestError::NotOffered)
      ));
      match asked.download(catalog, open, &runtime) {
        Ok(mut file) => {
          assert!(offered);
          let read = file.read_at(0, text.len()).map_err(|e| e.to_string())?;
          assert_eq!(read, text);
          let part = file.read_at(300_000, 1000).map_err(|e| e.to_string())?;
          assert_eq!(part, text[300_000..301_000]);
        }
        Err(e) => assert!(!offered && matches!(e, GuestError::NotOffered), "{e}"),
      }
      Ok(())
    })
    .await?;
    let _ = stop.send(());
    running.await??;
    looked?;
    assert!(matches!(guests.catalogs(), Err(GuestError::Away)));
  }
  publisher.shutdown().await?;
  Ok(())
}
