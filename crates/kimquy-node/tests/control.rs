//! Commands reach a running node through its control channel.

use std::error::Error;
use std::fs;
use std::path::Path;
use std::time::Duration;

use kimquy_catalog::License;
use kimquy_node::{
  CONTROL_FILE, Catalogs, ControlClient, Event, FileInfo, NewRecovery, Node, NodeConfig, Reply,
  Request,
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
    kind: kimquy_catalog::CatalogKind::Content,
    name: name.into(),
    contact: "takedown@example.org".into(),
    defaults: Default::default(),
    recovery: NewRecovery::File(offline.path().join(format!("{name}.key"))),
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

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_of_a_catalog_lists_its_folders_then_its_files() -> TestResult {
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
  wait_for(&folder.path().join(CONTROL_FILE), true).await?;
  let send = |request: &Request| -> Result<Reply, Box<dyn Error>> {
    Ok(
      ControlClient::connect(folder.path())?
        .ok_or("no node")?
        .send(request)?,
    )
  };
  let Reply::Catalog(catalog) = send(&Request::CreateCatalog {
    kind: kimquy_catalog::CatalogKind::Content,
    name: "reels".into(),
    contact: "takedown@example.org".into(),
    defaults: Default::default(),
    recovery: NewRecovery::File(offline.path().join("recovery.key")),
  })?
  else {
    return Err("no catalog".into());
  };
  // "reels.txt" shares the start of its name with the folder.
  for path in [
    "reels/b.txt",
    "reels/A.txt",
    "reels/1962/deep/c.txt",
    "reels.txt",
  ] {
    let file = offline.path().join("file.txt");
    fs::write(&file, path)?;
    send(&Request::Publish {
      catalog,
      file,
      info: FileInfo {
        path: path.into(),
        title: path.into(),
        media_type: None,
        license: License::Spdx("CC0-1.0".into()),
        attribution: None,
        sources: vec![],
      },
    })?;
  }
  let list = |path: &str, skip: u64| -> Result<_, Box<dyn Error>> {
    let path = path.to_string();
    let Reply::CatalogFolder(found) = send(&Request::CatalogFolder {
      catalog,
      path,
      skip,
    })?
    else {
      return Err("no folder".into());
    };
    assert!(!found.more);
    let folders: Vec<_> = found
      .folders
      .into_iter()
      .map(|f| (f.name, f.files, f.bytes))
      .collect();
    let files: Vec<_> = found.files.into_iter().map(|f| f.path).collect();
    Ok((folders, files))
  };
  let bytes = ("reels/b.txt".len() + "reels/A.txt".len() + "reels/1962/deep/c.txt".len()) as u64;
  assert_eq!(
    list("", 0)?,
    (
      vec![("reels".to_string(), 3, bytes)],
      vec!["reels.txt".to_string()]
    )
  );
  let (folders, files) = list("reels", 0)?;
  assert_eq!(folders[0].0, "1962");
  assert_eq!(files, ["reels/A.txt", "reels/b.txt"]);
  assert_eq!(list("reels", 2)?, (vec![], vec!["reels/b.txt".to_string()]));
  assert_eq!(list("reel", 0)?, (vec![], vec![]));

  let _ = stop.send(());
  running.await??;
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_node_takes_a_changed_configuration_without_a_restart() -> TestResult {
  let folder = tempfile::tempdir()?;
  let offline = tempfile::tempdir()?;
  let config = offline.path().join("kimquy.toml");
  let base = "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n";
  fs::write(&config, base)?;
  let node = Node::start(folder.path(), NodeConfig::load(&config)?).await?;
  let restarts = node.restart_requests();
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
  let send = |request: &Request| -> Result<Reply, Box<dyn Error>> {
    Ok(
      ControlClient::connect(folder.path())?
        .ok_or("no node")?
        .send(request)?,
    )
  };

  let Reply::Catalog(catalog) = send(&Request::CreateCatalog {
    kind: kimquy_catalog::CatalogKind::Content,
    name: "owned".into(),
    contact: "takedown@example.org".into(),
    defaults: Default::default(),
    recovery: NewRecovery::File(offline.path().join("owned.key")),
  })?
  else {
    return Err("no catalog".into());
  };
  let text = offline.path().join("text.txt");
  fs::write(&text, "Sơn Tinh Thủy Tinh\n".repeat(100))?;
  let Reply::Content(content) = send(&Request::Publish {
    catalog,
    file: text,
    info: FileInfo {
      path: "text.txt".into(),
      title: "Sơn Tinh Thủy Tinh".into(),
      media_type: None,
      license: License::Spdx("CC0-1.0".into()),
      attribution: None,
      sources: vec![],
    },
  })?
  else {
    return Err("no ContentID".into());
  };

  fs::write(
    &config,
    format!(
      "{base}dht_per_range = 5\n\n[serve]\nupload_rate = 1000000\n\n[sharing]\ncache = \"1 GiB\"\n\n[blocklist]\nlocal = [\"{content}\"]\n\n[catalog.\"{catalog}\"]\nstorage.quota = \"1 GiB\"\n"
    ),
  )?;
  let reloaded = send(&Request::Reload {
    config: config.clone(),
  })?;
  assert!(
    matches!(&reloaded, Reply::Reloaded(restart) if restart == &["network.dht_per_range"]),
    "only options read at the start wait for a restart: {reloaded:?}"
  );
  let Reply::Overview(overview) = send(&Request::Overview)? else {
    return Err("no overview".into());
  };
  let shown = overview
    .catalogs
    .iter()
    .find(|c| c.catalog == catalog)
    .ok_or("catalog not shown")?;
  assert!(
    shown.followed && shown.quota == 1 << 30,
    "the follow applies at once"
  );
  let read = send(&Request::Read {
    content,
    out: offline.path().join("copy.txt"),
  });
  assert!(read.is_err(), "the blocklist applies at once: {read:?}");

  // Set back to the value the node started with, the option waits no more.
  let started = fs::read_to_string(&config)?.replace("dht_per_range = 5\n", "");
  fs::write(&config, started)?;
  let reloaded = send(&Request::Reload {
    config: config.clone(),
  })?;
  assert_eq!(reloaded, Reply::Reloaded(vec![]));

  assert_eq!(send(&Request::Restart)?, Reply::Restarting);
  tokio::time::timeout(Duration::from_secs(5), restarts.notified())
    .await
    .map_err(|_| "the program that runs the node is not told to restart it")?;

  let _ = stop.send(());
  running.await??;
  Ok(())
}
