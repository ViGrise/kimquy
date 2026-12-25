//! The `kimquy` command, run as a user would.

use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

type TestResult = Result<(), Box<dyn Error>>;

fn kimquy(store: &Path, config: &Path, args: &[&str]) -> Result<Output, Box<dyn Error>> {
  let output = Command::new(env!("CARGO_BIN_EXE_kimquy"))
    .arg("--store")
    .arg(store)
    .arg("--config")
    .arg(config)
    .args(args)
    .output()?;
  Ok(output)
}

fn stdout(output: &Output) -> Result<String, Box<dyn Error>> {
  if !output.status.success() {
    return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
  }
  Ok(String::from_utf8(output.stdout.clone())?)
}

#[test]
fn a_publisher_creates_a_catalog_publishes_and_removes_a_file() -> TestResult {
  let home = tempfile::tempdir()?;
  let store = home.path().join("store");
  let config = home.path().join("kimquy.toml");
  let recovery = home.path().join("offline").join("recovery.key");

  let created = stdout(&kimquy(
    &store,
    &config,
    &[
      "catalog",
      "create",
      "--name",
      "Ca dao",
      "--contact",
      "takedown@example.org",
      "--recovery-key-out",
      recovery.to_str().ok_or("path")?,
    ],
  )?)?;
  let catalog = created.trim().to_string();
  assert_eq!(catalog.len(), 64);
  assert!(recovery.exists() && !recovery.starts_with(&store));

  let poem = home.path().join("ca-dao.txt");
  fs::write(&poem, "Công cha như núi Thái Sơn\n".repeat(1000))?;
  let refused = kimquy(
    &store,
    &config,
    &[
      "publish",
      poem.to_str().ok_or("path")?,
      "--catalog",
      &catalog,
      "--license",
      "public-domain",
    ],
  )?;
  assert!(
    !refused.status.success(),
    "public domain without a basis is refused"
  );

  let published = stdout(&kimquy(
    &store,
    &config,
    &[
      "publish",
      poem.to_str().ok_or("path")?,
      "--catalog",
      &catalog,
      "--license",
      "public-domain",
      "--basis",
      "folk poetry, no known author",
      "--jurisdiction",
      "*",
      "--title",
      "Ca dao",
    ],
  )?)?;
  let content_id = published.trim().to_string();

  let files = stdout(&kimquy(&store, &config, &["catalog", "files", &catalog])?)?;
  assert!(
    files.contains(&content_id) && files.contains("ca-dao.txt") && files.contains("public-domain"),
    "{files}"
  );
  let list = stdout(&kimquy(&store, &config, &["catalog", "list"])?)?;
  assert!(
    list.contains("Ca dao") && list.contains("1 files"),
    "{list}"
  );
  let kept = stdout(&kimquy(&store, &config, &["store", "ls"])?)?;
  assert!(
    kept.contains("ca-dao.txt") && kept.contains("whole"),
    "{kept}"
  );
  let reindexed = stdout(&kimquy(&store, &config, &["store", "reindex"])?)?;
  assert!(reindexed.contains("whole files: 1"), "{reindexed}");

  stdout(&kimquy(
    &store,
    &config,
    &[
      "unpublish",
      &content_id,
      "--catalog",
      &catalog,
      "--reason",
      "error",
    ],
  )?)?;
  let files = stdout(&kimquy(&store, &config, &["catalog", "files", &catalog])?)?;
  assert!(files.trim().is_empty(), "{files}");

  // The owner key is lost with the keys folder; the recovery key replaces it.
  fs::remove_dir_all(store.join("keys"))?;
  let next = recovery.with_file_name("next-recovery.key");
  let recover = [
    "catalog",
    "recover",
    &catalog,
    "--recovery-key",
    recovery.to_str().ok_or("path")?,
    "--new-recovery-key-out",
    next.to_str().ok_or("path")?,
  ];
  stdout(&kimquy(&store, &config, &recover)?)?;
  assert!(next.exists());
  assert!(
    !kimquy(&store, &config, &recover)?.status.success(),
    "a recovery key works once"
  );
  let publish = [
    "publish",
    poem.to_str().ok_or("path")?,
    "--catalog",
    &catalog,
    "--license",
    "CC0-1.0",
    "--title",
    "Ca dao",
  ];
  stdout(&kimquy(&store, &config, &publish)?)?;
  Ok(())
}

#[test]
fn a_license_is_declared_for_a_folder_and_for_the_whole_publish_folder() -> TestResult {
  let home = tempfile::tempdir()?;
  let (store, config) = (home.path().join("store"), home.path().join("kimquy.toml"));
  let data = home.path().join("data");
  fs::create_dir_all(data.join("songs"))?;
  fs::write(data.join("songs/a.txt"), "a")?;
  fs::write(data.join("b.txt"), "b")?;
  let run = |args: &[&str]| stdout(&kimquy(&store, &config, args)?);
  let recovery = home.path().join("recovery.key");
  let catalog = run(&[
    "catalog",
    "create",
    "--name",
    "Ca dao",
    "--contact",
    "takedown@example.org",
    "--recovery-key-out",
    &recovery.display().to_string(),
  ])?;
  let table = format!(
    "[[folder]]\npath = {data:?}\ncatalog = \"{}\"\n",
    catalog.trim()
  );
  fs::write(&config, table)?;
  assert!(run(&["folder", "status"])?.contains("pending a license: 2"));

  let songs = data.join("songs").display().to_string();
  let license = ["folder", "license", &songs, "--license", "CC-BY-4.0"];
  assert_eq!(run(&license)?, "changed: 0 files, 1 folders\n");
  assert!(run(&["folder", "status"])?.contains("pending a license: 1"));

  let whole = data.display().to_string();
  run(&["folder", "license", &whole, "--license", "CC0-1.0"])?;
  assert!(fs::read_to_string(&config)?.contains("default_license = \"CC0-1.0\""));
  assert!(!run(&["folder", "status"])?.contains("pending"));

  let outside = recovery.display().to_string();
  let refused = kimquy(&store, &config, &["folder", "license", &outside, "--clear"])?;
  assert!(!refused.status.success());
  Ok(())
}

#[test]
fn pinning_a_followed_catalog_sets_its_option() -> TestResult {
  let home = tempfile::tempdir()?;
  let config = home.path().join("kimquy.toml");
  let catalog = "44".repeat(32);
  let other = "55".repeat(32);
  fs::write(
    &config,
    format!(
      "# my node\n[catalog.\"{catalog}\"]\nstorage.quota = \"5 GiB\"\n\n[catalog.\"{other}\"]\nstorage.quota = 0\n"
    ),
  )?;
  let pin = |args: &[&str]| kimquy(home.path(), &config, args);
  assert!(pin(&["pin", &catalog])?.status.success());
  let shown = |id: &str| {
    stdout(&kimquy(
      home.path(),
      &config,
      &["config", "show", "--catalog", id],
    )?)
  };
  assert!(shown(&catalog)?.contains("storage.pin = \"full\"  (catalog)"));
  assert!(shown(&other)?.contains("storage.pin = \"none\"  (default)"));
  assert!(pin(&["pin", &catalog, "--none"])?.status.success());
  assert!(shown(&catalog)?.contains("storage.pin = \"none\"  (catalog)"));
  assert!(fs::read_to_string(&config)?.starts_with("# my node\n"));
  assert!(
    !pin(&["pin", &"66".repeat(32)])?.status.success(),
    "a catalog the file does not follow is refused"
  );
  Ok(())
}

#[test]
fn following_a_catalog_adds_it_with_its_quota() -> TestResult {
  let home = tempfile::tempdir()?;
  let config = home.path().join("kimquy.toml");
  fs::write(
    &config,
    "[network]\npublic_network = false\naddress = \"public\"\n",
  )?;
  let catalog = "33".repeat(32);
  let follow = |quota: Option<&str>| {
    let mut args = vec!["catalog", "follow", catalog.as_str()];
    if let Some(quota) = quota {
      args.extend(["--quota", quota]);
    }
    kimquy(home.path(), &config, &args)
  };
  assert!(follow(Some("5 GiB"))?.status.success());
  let scoped = stdout(&kimquy(
    home.path(),
    &config,
    &["config", "show", "--catalog", &catalog],
  )?)?;
  assert!(
    scoped.contains("storage.quota = 5368709120  (catalog)"),
    "{scoped}"
  );
  assert!(
    fs::read_to_string(&config)?
      .starts_with("[network]\npublic_network = false\naddress = \"public\"\n"),
    "the rest of the file stays as it was"
  );
  // Following twice, or without a quota outside a terminal, is refused.
  assert!(!follow(Some("1 GiB"))?.status.success());
  fs::write(&config, "")?;
  assert!(!follow(None)?.status.success());
  assert!(!follow(Some("lots"))?.status.success());
  Ok(())
}

#[test]
fn config_show_names_the_scope_of_each_value() -> TestResult {
  let home = tempfile::tempdir()?;
  let config = home.path().join("kimquy.toml");
  let catalog = "22".repeat(32);
  fs::write(
    &config,
    format!("[storage]\nquota = \"10 GiB\"\n\n[catalog.\"{catalog}\"]\nstorage.quota = 0\n"),
  )?;

  let global = stdout(&kimquy(home.path(), &config, &["config", "show"])?)?;
  assert!(
    global.contains("storage.quota = 10737418240  (global)"),
    "{global}"
  );
  assert!(
    global.contains("network.address = \"public\"  (default)"),
    "{global}"
  );
  let scoped = stdout(&kimquy(
    home.path(),
    &config,
    &["config", "show", "--catalog", &catalog],
  )?)?;
  assert!(scoped.contains("storage.quota = 0  (catalog)"), "{scoped}");

  fs::write(
    &config,
    "[network]\npublic_network = false\naddress = \"relay-only\"\n",
  )?;
  let refused = kimquy(home.path(), &config, &["config", "show"])?;
  assert!(!refused.status.success());
  assert!(String::from_utf8_lossy(&refused.stderr).contains("network.relays"));
  Ok(())
}

#[test]
fn search_before_the_node_built_an_index_says_so() -> TestResult {
  let home = tempfile::tempdir()?;
  let output = kimquy(
    home.path(),
    &home.path().join("kimquy.toml"),
    &["search", "kieu"],
  )?;
  assert!(!output.status.success());
  assert!(String::from_utf8_lossy(&output.stderr).contains("run the node first"));
  Ok(())
}

/// A PDF file with one page that says `text`.
fn pdf(text: &str) -> Vec<u8> {
  let page = format!("BT /F1 24 Tf 72 700 Td ({text}) Tj ET");
  let objects = [
    "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
    format!("<< /Length {} >>\nstream\n{page}\nendstream", page.len()),
    "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_string(),
  ];
  let mut file = "%PDF-1.4\n".to_string();
  let mut offsets = Vec::new();
  for (n, object) in (1..).zip(&objects) {
    offsets.push(file.len());
    file.push_str(&format!("{n} 0 obj\n{object}\nendobj\n"));
  }
  let table = file.len();
  file.push_str(&format!(
    "xref\n0 {}\n0000000000 65535 f \n",
    objects.len() + 1
  ));
  for offset in offsets {
    file.push_str(&format!("{offset:010} 00000 n \n"));
  }
  file.push_str(&format!(
    "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n",
    objects.len() + 1
  ));
  file.into_bytes()
}

#[test]
fn commands_reach_a_running_node_and_a_stopped_one() -> TestResult {
  let home = tempfile::tempdir()?;
  let store = home.path().join("store");
  let config = home.path().join("kimquy.toml");
  fs::write(
    &config,
    "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n\n[search]\nindex_content = true\n",
  )?;
  let mut node = Command::new(env!("CARGO_BIN_EXE_kimquy"))
    .arg("--store")
    .arg(&store)
    .arg("--config")
    .arg(&config)
    .arg("run")
    .stdout(Stdio::null())
    .spawn()?;
  let control = store.join("control");
  // The node has the store open before it answers commands, which wait for it.
  // A command that comes earlier opens the store itself, and the node ends.
  let deadline = Instant::now() + Duration::from_secs(60);
  while !store.join("index.redb").exists() {
    assert!(Instant::now() < deadline, "the node opened no store");
    std::thread::sleep(Duration::from_millis(5));
  }

  // Paths are relative to the command's working folder, which the node does not share.
  let in_home = |args: &[&str]| -> Result<String, Box<dyn Error>> {
    stdout(
      &Command::new(env!("CARGO_BIN_EXE_kimquy"))
        .current_dir(home.path())
        .arg("--store")
        .arg(&store)
        .arg("--config")
        .arg(&config)
        .args(args)
        .output()?,
    )
  };
  let result = (|| -> Result<(String, String, String), Box<dyn Error>> {
    let catalog = in_home(&[
      "catalog",
      "create",
      "--name",
      "Tục ngữ",
      "--contact",
      "takedown@example.org",
      "--recovery-key-out",
      "recovery.key",
    ])?;
    fs::write(home.path().join("tuc-ngu.txt"), "Uống nước nhớ nguồn\n")?;
    let content = in_home(&[
      "publish",
      "tuc-ngu.txt",
      "--catalog",
      catalog.trim(),
      "--license",
      "CC0-1.0",
    ])?;
    let status = in_home(&["catalog", "status", catalog.trim()])?;
    // The running node takes the text of PDF files it keeps, and one that is
    // no PDF does not stop it.
    fs::write(home.path().join("broken.pdf"), "%PDF-1.4 and nothing else")?;
    fs::write(home.path().join("report.pdf"), pdf("Turtles carry steles"))?;
    for file in ["broken.pdf", "report.pdf"] {
      in_home(&[
        "publish",
        file,
        "--catalog",
        catalog.trim(),
        "--license",
        "CC0-1.0",
      ])?;
    }
    let mut found = String::new();
    for _ in 0..200 {
      found = in_home(&["search", "steles"])?;
      if found.contains("report.pdf") {
        break;
      }
      std::thread::sleep(Duration::from_millis(50));
    }
    assert!(found.contains("report.pdf"), "{found}");
    Ok((catalog, content, status))
  })();
  // A node killed outright leaves its control file behind.
  node.kill()?;
  node.wait()?;
  let (catalog, content, status) = result?;
  assert!(
    status.starts_with("holders: 1\n") && status.contains("files: 1, below target:"),
    "{status}"
  );
  assert!(home.path().join("recovery.key").exists());
  assert!(control.exists());

  in_home(&["unpublish", content.trim(), "--catalog", catalog.trim()])?;
  let files = in_home(&["catalog", "files", catalog.trim()])?;
  assert!(!files.contains("tuc-ngu.txt"), "{files}");
  Ok(())
}

#[cfg(unix)]
#[test]
fn a_node_told_to_terminate_stops_in_order() -> TestResult {
  let home = tempfile::tempdir()?;
  let store = home.path().join("store");
  let config = home.path().join("kimquy.toml");
  fs::write(
    &config,
    "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n",
  )?;
  let mut node = Command::new(env!("CARGO_BIN_EXE_kimquy"))
    .arg("--store")
    .arg(&store)
    .arg("--config")
    .arg(&config)
    .arg("run")
    .stdout(Stdio::null())
    .spawn()?;
  let control = store.join("control");
  for _ in 0..600 {
    if control.exists() {
      break;
    }
    std::thread::sleep(Duration::from_millis(50));
  }
  Command::new("kill")
    .args(["-TERM", &node.id().to_string()])
    .status()?;
  assert!(node.wait()?.success());
  assert!(
    !control.exists(),
    "a node that stops removes its control file"
  );
  Ok(())
}

#[test]
fn an_owner_edits_a_catalog_and_shares_it_with_another_node() -> TestResult {
  let home = tempfile::tempdir()?;
  let store = home.path().join("store");
  let config = home.path().join("kimquy.toml");
  let other = home.path().join("other");
  let run = |store: &Path, args: &[&str]| -> Result<String, Box<dyn Error>> {
    Ok(stdout(&kimquy(store, &config, args)?)?.trim().to_string())
  };
  let create = |kind: &str| -> Result<String, Box<dyn Error>> {
    let key = home.path().join(format!("{kind}.key"));
    run(
      &store,
      &[
        "catalog",
        "create",
        "--kind",
        kind,
        "--name",
        kind,
        "--contact",
        "old@example.org",
        "--recovery-key-out",
        key.to_str().ok_or("path")?,
      ],
    )
  };
  let catalog = create("content")?;
  let recovery = home.path().join("content.key");
  let contact = ["catalog", "edit", &catalog, "--contact", "new@example.org"];
  run(&store, &contact)?;
  assert!(run(&store, &["catalog", "edit", &catalog]).is_err());

  let key = run(&other, &["signer", "key", &catalog])?;
  run(
    &store,
    &["signer", "add", &catalog, &key, "--label", "reading room"],
  )?;
  let shown = run(&store, &["catalog", "show", &catalog])?;
  assert!(
    shown.contains("new@example.org") && shown.contains(&key) && shown.contains("reading room"),
    "{shown}"
  );
  run(&store, &["signer", "revoke", &catalog, &key])?;
  assert!(!run(&store, &["catalog", "show", &catalog])?.contains(&key));

  // Asking to own a catalog needs a node that knows it, and its owner needs no request.
  let request = home.path().join("owner.request");
  let next = home.path().join("next-recovery.key");
  let ask = [
    "catalog",
    "request-owner",
    &catalog,
    "--out",
    request.to_str().ok_or("path")?,
    "--new-recovery-key-out",
    next.to_str().ok_or("path")?,
  ];
  assert!(run(&other, &ask).is_err());
  assert!(run(&store, &ask).is_err());
  assert!(!request.exists() && !next.exists());
  let reading_room = home.path().join("reading-room");
  let heads = |store: &Path| store.join("catalogs");
  copy_folder(&heads(&store), &heads(&reading_room))?;
  let key = run(&reading_room, &ask)?;
  let transfer = [
    "catalog",
    "transfer",
    &catalog,
    "--to",
    request.to_str().ok_or("path")?,
    "--key",
    &key,
    "--recovery-key",
    recovery.to_str().ok_or("path")?,
  ];
  run(&store, &transfer)?;
  assert!(run(&store, &contact).is_err());
  assert!(run(&store, &["catalog", "show", &catalog])?.contains(&key));

  let directory = create("directory")?;
  run(&store, &["directory", "add", &directory, &catalog])?;
  let listed = ["catalog", "list", "--directory", &directory];
  assert!(run(&store, &listed)?.contains(&catalog));
  run(&store, &["directory", "remove", &directory, &catalog])?;
  assert!(run(&store, &listed)?.is_empty());

  let blocklist = create("blocklist")?;
  let file = "7".repeat(64);
  let block = ["blocklist", "add", &blocklist, &file, "--reason", "legal"];
  run(&store, &block)?;
  let known = run(&store, &["catalog", "list"])?;
  assert!(known.contains("1 blocked"), "{known}");
  run(&store, &["blocklist", "remove", &blocklist, &file])?;
  Ok(())
}

fn copy_folder(from: &Path, to: &Path) -> std::io::Result<()> {
  fs::create_dir_all(to)?;
  for entry in fs::read_dir(from)? {
    let entry = entry?;
    let to = to.join(entry.file_name());
    if entry.file_type()?.is_dir() {
      copy_folder(&entry.path(), &to)?;
    } else {
      fs::copy(entry.path(), to)?;
    }
  }
  Ok(())
}

#[test]
fn a_running_node_writes_log_files_and_asks_for_a_backup() -> TestResult {
  let home = tempfile::tempdir()?;
  let (store, logs) = (home.path().join("store"), home.path().join("logs"));
  let config = home.path().join("kimquy.toml");
  fs::write(
    &config,
    format!(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n\n[log]\nfolder = {logs:?}\n"
    ),
  )?;
  let recovery = home.path().join("recovery.key");
  let recovery = recovery.to_str().ok_or("path")?;
  let create = [
    "catalog",
    "create",
    "--name",
    "Ca dao",
    "--contact",
    "takedown@example.org",
    "--recovery-key-out",
    recovery,
  ];
  let catalog = stdout(&kimquy(&store, &config, &create)?)?;
  let catalog = catalog.trim();

  let mut node = Command::new(env!("CARGO_BIN_EXE_kimquy"))
    .arg("--store")
    .arg(&store)
    .arg("--config")
    .arg(&config)
    .args(["run", "--log-format", "json"])
    .env_remove("RUST_LOG")
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .spawn()?;
  let reminder = || -> Option<String> {
    let file = fs::read_dir(&logs).ok()?.next()?.ok()?;
    let text = fs::read_to_string(file.path()).ok()?;
    let line = text.lines().find(|line| line.contains("Back up"))?;
    Some(line.to_string())
  };
  let latest = std::time::Instant::now() + Duration::from_secs(60);
  while reminder().is_none() && std::time::Instant::now() < latest {
    std::thread::sleep(Duration::from_millis(100));
  }
  let line = reminder();
  node.kill()?;
  node.wait()?;
  let line = line.ok_or("no reminder in the log file")?;
  assert!(line.starts_with('{') && line.contains(catalog), "{line}");

  let check = ["catalog", "check-recovery-key", catalog, "--recovery-key"];
  stdout(&kimquy(
    &store,
    &config,
    &[&check[..], &[recovery]].concat(),
  )?)?;
  let keys = stdout(&kimquy(&store, &config, &["catalog", "keys"])?)?;
  assert!(keys.contains("checked 0 days ago"), "{keys}");
  Ok(())
}
