//! The page for guests: what they see and may download, and what they never
//! reach.

#![cfg(feature = "http")]

use std::error::Error;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::time::{Duration, Instant};

use kimquy_api::guest;
use kimquy_catalog::{CatalogKind, License, RemovalReason};
use kimquy_node::{ControlClient, FileInfo, NewRecovery, Node, NodeConfig, Reply, Request};
use serde_json::{Value, json};

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

/// Calls the page for guests at `base`.
fn ask(base: &str, method: &str, params: Value) -> TestResult<(u16, Value)> {
  let agent = agent();
  let body = json!({ "method": method, "params": params }).to_string();
  let request = agent
    .post(format!("{base}/api/call"))
    .header("Content-Type", "application/json");
  let answer = request.send(body)?;
  let status = answer.status().as_u16();
  let text = answer.into_body().read_to_string()?;
  Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
}

fn agent() -> ureq::Agent {
  ureq::Agent::config_builder()
    .http_status_as_error(false)
    .build()
    .into()
}

/// Downloads a file, or a range of it, and returns its status and bytes.
fn download(
  base: &str,
  catalog: &str,
  content: &str,
  range: Option<&str>,
) -> TestResult<(u16, Vec<u8>)> {
  let mut request = agent().get(format!("{base}/api/files/{catalog}/{content}"));
  if let Some(range) = range {
    request = request.header("Range", range);
  }
  let answer = request.call()?;
  let status = answer.status().as_u16();
  Ok((status, answer.into_body().read_to_vec()?))
}

/// The status and the text of the page `path`.
fn read(base: &str, path: &str) -> TestResult<(u16, String)> {
  let answer = agent().get(format!("{base}{path}")).call()?;
  let status = answer.status().as_u16();
  Ok((status, answer.into_body().read_to_string()?))
}

/// What other programs read: the same files as on the page, and no others.
fn feeds(base: &str, open: &str, private: &str, drum: &str, secret: &str) -> TestResult {
  let (_, root) = read(base, "/opds")?;
  assert!(root.contains("<title>City Library</title>"), "{root}");
  assert!(root.contains(&format!("href=\"/opds/{open}\"")), "{root}");
  assert!(!root.contains(private), "{root}");
  assert_eq!(read(base, &format!("/opds/{private}"))?.0, 404);
  let (_, files) = read(base, &format!("/opds/{open}"))?;
  assert_eq!(files.matches("<entry>").count(), 2, "{files}");
  let place = format!("/api/files/{open}/{drum}");
  assert!(files.contains(&format!("href=\"{place}\"")), "{files}");
  assert!(
    files.contains("<rights>CC-BY-4.0 (Museum)</rights>"),
    "{files}"
  );
  assert!(!files.contains("rel=\"next\""), "{files}");

  let oai = |query: &str| -> TestResult<String> { Ok(read(base, &format!("/oai?{query}"))?.1) };
  let about = oai("verb=Identify")?;
  assert!(
    about.contains(&format!("<baseURL>{base}/oai</baseURL>")),
    "{about}"
  );
  assert!(
    about.contains("<adminEmail>takedown@example.org</adminEmail>"),
    "{about}"
  );
  let sets = oai("verb=ListSets")?;
  assert!(sets.contains(open) && !sets.contains(private), "{sets}");
  let records = oai("verb=ListRecords&metadataPrefix=oai_dc")?;
  assert_eq!(records.matches("<record>").count(), 2, "{records}");
  assert!(records.contains(&format!("{base}{place}")), "{records}");
  let one = |catalog: &str, content: &str| {
    oai(&format!(
      "verb=GetRecord&metadataPrefix=oai_dc&identifier=oai:kimquy.org:{catalog}/{content}"
    ))
  };
  assert!(one(open, drum)?.contains("<dc:title>Drum a/b/drum.txt</dc:title>"));
  for (error, answer) in [
    ("idDoesNotExist", one(private, secret)?),
    ("idDoesNotExist", one(open, secret)?),
    (
      "noRecordsMatch",
      oai(&format!(
        "verb=ListRecords&metadataPrefix=oai_dc&set={private}"
      ))?,
    ),
    (
      "noRecordsMatch",
      oai("verb=ListIdentifiers&metadataPrefix=oai_dc&until=1999-12-31")?,
    ),
    (
      "cannotDisseminateFormat",
      oai("verb=ListRecords&metadataPrefix=marc21")?,
    ),
    ("badArgument", oai("verb=ListRecords")?),
    (
      "badResumptionToken",
      oai("verb=ListRecords&resumptionToken=x")?,
    ),
    ("badVerb", oai("verb=Drop")?),
  ] {
    assert!(
      answer.contains(&format!("code=\"{error}\"")),
      "{error}: {answer}"
    );
  }
  Ok(())
}

fn send(store: &Path, request: &Request) -> TestResult<Reply> {
  Ok(
    ControlClient::connect(store)?
      .ok_or("no node")?
      .send(request)?,
  )
}

#[tokio::test(flavor = "multi_thread")]
async fn guests_see_the_catalogs_shown_to_them_and_nothing_else() -> TestResult {
  let store = tempfile::tempdir()?;
  let work = tempfile::tempdir()?;
  let config = work.path().join("kimquy.toml");
  let base_config =
    "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\nname = \"City Library\"\n";
  fs::write(&config, base_config)?;
  let mut node = Node::start(store.path(), NodeConfig::load(&config)?).await?;
  let guests = node.guests();
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
  let base = format!("http://{}", listener.local_addr()?);
  let server = tokio::spawn(kimquy_api::http::serve(
    listener,
    guest::router(guests, None),
    std::future::pending(),
  ));
  let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
  let running = tokio::spawn(node.run_until(
    Duration::from_secs(3600),
    async {
      let _ = stopped.await;
    },
    |_| {},
  ));

  let folder = store.path().to_path_buf();
  let place = work.path().to_path_buf();
  let checked = tokio::task::spawn_blocking(move || -> Result<(), String> {
    look(&folder, &place, &config, base_config, &base).map_err(|e| e.to_string())
  })
  .await?;
  let _ = stop.send(());
  running.await??;
  server.abort();
  checked.map_err(Into::into)
}

fn look(store: &Path, work: &Path, config: &Path, base_config: &str, base: &str) -> TestResult {
  let until = Instant::now() + Duration::from_secs(20);
  while ControlClient::connect(store)?.is_none() {
    assert!(Instant::now() < until, "the node did not start");
    std::thread::sleep(Duration::from_millis(50));
  }
  let mut made = Vec::new();
  for name in ["open", "private"] {
    let Reply::Catalog(catalog) = send(
      store,
      &Request::CreateCatalog {
        kind: CatalogKind::Content,
        name: name.into(),
        contact: "takedown@example.org".into(),
        defaults: Default::default(),
        recovery: NewRecovery::File(work.join(format!("{name}.key"))),
      },
    )?
    else {
      return Err("no catalog".into());
    };
    made.push(catalog);
  }
  let (open, private) = (made[0], made[1]);
  let text: Vec<u8> = "Trống đồng\n".repeat(60_000).into_bytes();
  let mut published = Vec::new();
  for (catalog, path) in [
    (open, "a/b/drum.txt"),
    (open, "top.txt"),
    (private, "x.txt"),
  ] {
    let file = work.join("file.txt");
    fs::write(&file, [path.as_bytes(), &text].concat())?;
    let info = FileInfo {
      path: path.into(),
      title: format!("Drum {path}"),
      media_type: None,
      license: License::Spdx("CC-BY-4.0".into()),
      attribution: Some("Museum".into()),
      sources: vec![],
    };
    let publish = Request::Publish {
      catalog,
      file,
      info,
    };
    let Reply::Content(content) = send(store, &publish)? else {
      return Err("no file".into());
    };
    published.push(content.to_string());
  }
  let (drum, secret) = (&published[0], &published[2]);
  let (open_id, private_id) = (open.to_string(), private.to_string());
  let set = |tables: &str| -> TestResult {
    fs::write(config, format!("{base_config}{tables}"))?;
    send(
      store,
      &Request::Reload {
        config: config.to_path_buf(),
      },
    )?;
    Ok(())
  };

  // A page that listens hears of what guests see, and of nothing else.
  let answer = agent().get(format!("{base}/api/events")).call()?;
  let (tell, heard) = std::sync::mpsc::channel();
  std::thread::spawn(move || {
    let lines = BufReader::new(answer.into_body().into_reader()).lines();
    for line in lines
      .map_while(Result::ok)
      .filter(|l| l.starts_with("data:"))
    {
      if tell.send(line).is_err() {
        return;
      }
    }
  });
  let hears = |within: u64| heard.recv_timeout(Duration::from_secs(within)).is_ok();
  set("[storage]\nquota = \"2 GiB\"\n")?;
  assert!(
    !hears(12),
    "guests were told of a setting that is not theirs"
  );

  // Nothing is shown until the operator says so.
  assert_eq!(ask(base, "catalogs", Value::Null)?, (200, json!([])));
  let shown = |downloads: &str, more: &str| {
    format!("[catalog.\"{open_id}\"]\nguest.show = true\nguest.downloads = \"{downloads}\"\n{more}")
  };
  set(&shown("whole", ""))?;
  assert!(hears(12), "guests were not told of a new catalog");
  let (_, catalogs) = ask(base, "catalogs", Value::Null)?;
  assert_eq!(catalogs.as_array().map(Vec::len), Some(1), "{catalogs}");
  assert_eq!(catalogs[0]["name"], "open");
  assert_eq!(catalogs[0]["contact"], "takedown@example.org");
  assert_eq!(catalogs[0]["files"], 2);

  let folder = |path: &str| {
    ask(
      base,
      "catalogFolder",
      json!({ "catalog": open_id, "path": path }),
    )
  };
  let (_, top) = folder("")?;
  assert_eq!(top["folders"][0]["name"], "a");
  assert_eq!(top["folders"][0]["files"], 1);
  assert_eq!(top["files"][0]["path"], "top.txt");
  let (_, inner) = folder("a/b")?;
  assert_eq!(inner["files"][0]["content"], *drum);
  assert_eq!(inner["files"][0]["attribution"], "Museum");
  assert_eq!(inner["files"][0]["offered"], true);

  // The other catalog and its file are as if they did not exist.
  let other = json!({ "catalog": private_id });
  assert_eq!(ask(base, "catalogFolder", other.clone())?.0, 404);
  assert_eq!(ask(base, "health", other)?.0, 404);
  assert_eq!(download(base, &private_id, secret, None)?.0, 404);
  assert_eq!(download(base, &open_id, secret, None)?.0, 404);

  // Calls of the operator do not exist here, and neither do its pages.
  for method in ["overview", "options", "configText", "networkMap", "status"] {
    let (status, answer) = ask(base, method, json!({ "catalog": open_id }))?;
    assert_eq!(status, 422, "{method}: {answer}");
  }
  let session = agent().post(format!("{base}/api/session")).send("{}")?;
  assert_eq!(session.status().as_u16(), 404);

  let whole = [b"a/b/drum.txt", &text[..]].concat();
  assert_eq!(download(base, &open_id, drum, None)?, (200, whole.clone()));
  let rest = download(base, &open_id, drum, Some("bytes=500000-"))?;
  assert_eq!(rest, (206, whole[500_000..].to_vec()));

  feeds(base, &open_id, &private_id, drum, secret)?;

  // To look only: files stay listed, and none can be downloaded.
  set(&shown("none", ""))?;
  let (_, feed) = read(base, &format!("/opds/{open_id}"))?;
  assert!(!feed.contains("<entry>"), "{feed}");
  let (_, records) = read(base, "/oai?verb=ListRecords&metadataPrefix=oai_dc")?;
  assert!(
    records.contains("<dc:title>Drum top.txt</dc:title>") && !records.contains("/api/files/")
  );
  assert_eq!(folder("a/b")?.1["files"][0]["offered"], false);
  assert_eq!(download(base, &open_id, drum, None)?.0, 403);

  // The rate holds: 870 kB at 1 MiB per second, of which a first piece is free.
  set(&format!(
    "[guest]\ntotal_rate = \"1 MiB\"\n\n{}",
    shown("all", "")
  ))?;
  let start = Instant::now();
  assert_eq!(download(base, &open_id, drum, None)?.0, 200);
  assert!(
    start.elapsed() > Duration::from_millis(500),
    "{:?}",
    start.elapsed()
  );

  // Of the node itself, guests see each part the operator shows.
  let (_, hidden) = ask(base, "node", Value::Null)?;
  assert_eq!(
    hidden,
    json!({ "about": null, "map": null, "invite": null })
  );
  set("[guest]\nshow_node = true\n")?;
  let (_, node) = ask(base, "node", Value::Null)?;
  assert_eq!(node["about"]["publicKey"].as_str().map(str::len), Some(64));
  assert!(node["about"]["used"].as_u64() > Some(0), "{node}");
  assert!(node["map"].is_null() && node["invite"].is_null(), "{node}");
  set("[guest]\nshow_invite = true\nshow_map = true\n")?;
  let (_, node) = ask(base, "node", Value::Null)?;
  assert!(node["about"].is_null(), "{node}");
  assert!(node["invite"].is_string(), "{node}");
  assert_eq!(node["map"]["countries"], json!({}));

  // A blocked file disappears, and a removed one too.
  set(&format!(
    "[blocklist]\nlocal = [\"{drum}\"]\n\n{}",
    shown("whole", "")
  ))?;
  assert_eq!(folder("a/b")?.0, 404, "the folder held that file alone");
  assert_eq!(download(base, &open_id, drum, None)?.0, 404);
  let gone = &published[1];
  let remove = Request::Unpublish {
    catalog: open,
    content: gone.parse()?,
    reason: RemovalReason::Error,
    note: None,
  };
  send(store, &remove)?;
  assert_eq!(folder("")?.1["files"], json!([]));
  assert_eq!(download(base, &open_id, gone, None)?.0, 404);
  Ok(())
}
