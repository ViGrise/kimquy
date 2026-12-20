//! Commands reach a running node through its control channel.

use std::error::Error;
use std::fs;
use std::path::Path;
use std::time::Duration;

use kimquy_catalog::License;
use kimquy_node::{
  CONTROL_FILE, Catalogs, ControlClient, Event, FileInfo, Node, NodeConfig, Reply, Request,
};

type TestResult = Result<(), Box<dyn Error>>;

async fn wait_for(path: &Path, present: bool) -> TestResult {
  for _ in 0..200 {
    if path.exists() == present {
      return Ok(());
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
  }
  Err(format!("{} present: {}", path.display(), !present).into())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_node_applies_requests_that_carry_its_cookie() -> TestResult {
  let folder = tempfile::tempdir()?;
  let offline = tempfile::tempdir()?;
  let node = Node::start(
    folder.path(),
    NodeConfig::parse("[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n")?,
  )
  .await?;
  let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
  let running = tokio::spawn(node.run_until(
    Duration::from_secs(3600),
    async {
      let _ = stopped.await;
    },
    |_| {},
  ));
  let control_file = folder.path().join(CONTROL_FILE);
  wait_for(&control_file, true).await?;

  let create = |name: &str| Request::CreateCatalog {
    name: name.into(),
    contact: "takedown@example.org".into(),
    defaults: Default::default(),
    recovery_out: offline.path().join(format!("{name}.key")),
  };
  let real = fs::read_to_string(&control_file)?;
  let (port, _) = real.trim().split_once(' ').ok_or("control file")?;
  fs::write(&control_file, format!("{port} {}\n", "00".repeat(32)))?;
  let guessed = ControlClient::connect(folder.path())?
    .ok_or("no node")?
    .send(&create("guessed"));
  assert!(guessed.is_err(), "a request without the cookie is refused");
  fs::write(&control_file, real)?;

  let Reply::Catalog(catalog) = ControlClient::connect(folder.path())?
    .ok_or("no node")?
    .send(&create("owned"))?
  else {
    return Err("no catalog".into());
  };
  let text = offline.path().join("text.txt");
  fs::write(&text, "Con Rồng cháu Tiên\n".repeat(100))?;
  let reply = ControlClient::connect(folder.path())?
    .ok_or("no node")?
    .send(&Request::Publish {
      catalog,
      file: text.clone(),
      info: FileInfo {
        path: "text.txt".into(),
        title: "Con Rồng cháu Tiên".into(),
        media_type: None,
        license: License::Spdx("CC0-1.0".into()),
        attribution: None,
        sources: vec![],
      },
    })?;
  let Reply::Content(content) = reply else {
    return Err("no ContentID".into());
  };
  let Reply::Overview(overview) = ControlClient::connect(folder.path())?
    .ok_or("no node")?
    .send(&Request::Overview)?
  else {
    return Err("no overview".into());
  };
  let shown = &overview.catalogs[0];
  assert_eq!((shown.catalog, shown.name.as_str()), (catalog, "owned"));
  assert_eq!((shown.entries, shown.files_held), (1, 1));
  assert!(shown.published && !shown.followed && shown.used > 0);
  assert_eq!(overview.activity[0].event, Event::Published(1));

  let copy = offline.path().join("copy.txt");
  let read = ControlClient::connect(folder.path())?
    .ok_or("no node")?
    .send(&Request::Read {
      content,
      out: copy.clone(),
    })?;
  assert!(
    matches!(read, Reply::Read(r) if r.from_store > 0),
    "{read:?}"
  );
  assert_eq!(fs::read(&copy)?, fs::read(&text)?);
  assert!(!offline.path().join("guessed.key").exists());

  let _ = stop.send(());
  running.await??;
  wait_for(&control_file, false).await?;
  assert!(ControlClient::connect(folder.path())?.is_none());
  let catalogs = Catalogs::open(folder.path())?;
  assert_eq!(catalogs.known()?, vec![catalog]);
  assert_eq!(
    catalogs
      .view::<kimquy_catalog::Record>(&catalog)?
      .ok_or("no view")?
      .1
      .len(),
    1
  );
  Ok(())
}
