//! The API over HTTP: who may call it, and what the calls do to a node.

#![cfg(feature = "http")]

use std::error::Error;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use kimquy_api::{Api, Host, NodeState, Places, Restart, http};
use kimquy_node::{Node, NodeConfig};
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

/// A node that runs elsewhere, so the API asks its program to restart it.
/// Counts how often it was asked to restart.
#[derive(Default)]
struct Elsewhere {
  restarts: AtomicUsize,
}

impl Host for Elsewhere {
  fn state(&self) -> NodeState {
    NodeState::Running { external: true }
  }

  fn restart(&self) -> Restart {
    self.restarts.fetch_add(1, Ordering::Relaxed);
    Restart::Needed
  }
}

/// Sends a request and returns its status, session cookie and JSON body.
fn send(
  url: &str,
  cookie: Option<&str>,
  body: &Value,
) -> Result<(u16, Option<String>, Value), Box<dyn Error>> {
  let agent: ureq::Agent = ureq::Agent::config_builder()
    .http_status_as_error(false)
    .build()
    .into();
  let mut request = agent.post(url).header("Content-Type", "application/json");
  if let Some(cookie) = cookie {
    request = request.header("Cookie", cookie);
  }
  let response = request.send(body.to_string())?;
  let cookie = response
    .headers()
    .get("set-cookie")
    .and_then(|c| c.to_str().ok())
    .map(String::from);
  let status = response.status().as_u16();
  let text = response.into_body().read_to_string()?;
  Ok((
    status,
    cookie,
    serde_json::from_str(&text).unwrap_or_default(),
  ))
}

type Run<'a> = &'a dyn Fn(&str, Value) -> Result<Value, Box<dyn Error>>;

/// Files from another computer: they arrive in pieces, go on where they
/// stopped, and enter a catalog or a publish folder under their paths.
fn check_uploads(
  base: &str,
  session: &str,
  run: Run<'_>,
  catalog: &str,
  shared: &str,
) -> TestResult {
  let put = |id: &str, at: usize, piece: &[u8], cookie: &str| -> Result<_, Box<dyn Error>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
      .http_status_as_error(false)
      .build()
      .into();
    let mut answer = agent
      .put(format!("{base}/api/uploads/{id}/{at}"))
      .header("Cookie", cookie)
      .send(piece)?;
    let body: Value =
      serde_json::from_str(&answer.body_mut().read_to_string()?).unwrap_or_default();
    Ok((answer.status().as_u16(), body["here"].as_u64()))
  };
  let open = |key: &str, text: &[u8]| -> Result<(String, u64), Box<dyn Error>> {
    let params = json!({ "key": key, "size": text.len() });
    let opened = run("openUpload", params)?;
    let id = opened["id"].as_str().ok_or("no id")?.to_string();
    Ok((id, opened["here"].as_u64().ok_or("no length")?))
  };
  let tries = std::cell::Cell::new(0);
  let finish_as =
    |to: Value, claim: Value, files: Value, replace: bool| -> Result<Value, Box<dyn Error>> {
      let attempt = tries.replace(tries.get() + 1).to_string();
      let params = json!({
        "to": to, "claim": claim, "files": files, "attempt": attempt, "replace": replace
      });
      let job = run("finishUploads", params)?;
      for _ in 0..600 {
        let answer = run("uploadJob", job.clone())?;
        if !answer["files"].is_null() {
          return Ok(answer["files"].clone());
        }
        std::thread::sleep(Duration::from_millis(50));
      }
      Err("the job did not end".into())
    };
  let finish = |to, claim, files| finish_as(to, claim, files, false);

  let song = "Gió đưa cành trúc la đà\n".repeat(500).into_bytes();
  let (id, here) = open("song", &song)?;
  assert_eq!(here, 0);
  assert_eq!(put(&id, 0, &song[..5000], "none")?.0, 401);
  assert_eq!(put(&id, 0, &song[..5000], session)?, (200, Some(5000)));
  // A piece that was taken, though its answer was lost, is sent again.
  assert_eq!(put(&id, 0, &song[..5000], session)?, (409, Some(5000)));
  assert_eq!(put("..%2F..%2Fnode", 0, b"x", session)?.0, 422);
  assert_eq!(put("node.key", 0, b"x", session)?.0, 422);
  let claim = json!({ "license": "CC0-1.0" });
  let file =
    |id: &str, name: &str, text: &[u8]| json!({ "id": id, "name": name, "size": text.len() });
  let to = json!({ "catalog": { "id": catalog, "folder": "north" } });
  let half = finish(
    to.clone(),
    claim.clone(),
    json!([file(&id, "old/song.txt", &song)]),
  )?;
  assert!(half[0]["error"].is_string(), "{half}");

  // The page was loaded again, and the person chose the same file.
  assert_eq!(open("song", &song)?, (id.clone(), 5000));
  assert_eq!(put(&id, 5000, &song[5000..], session)?.0, 200);
  let other = b"another song".to_vec();
  let (other_id, _) = open("other", &other)?;
  assert_eq!(put(&other_id, 0, &other, session)?.0, 200);
  let files = json!([
    file(&id, "old/song.txt", &song),
    file(&other_id, "../out.txt", &other)
  ]);
  let done = finish(to, claim.clone(), files)?;
  assert!(done[0]["content"].is_string(), "{done}");
  assert!(done[1]["error"].is_string(), "{done}");
  let inside = json!({ "catalog": catalog, "path": "north/old" });
  let listed = run("catalogFolder", inside)?;
  assert_eq!(listed["files"][0]["path"], "north/old/song.txt");
  assert_eq!(listed["files"][0]["held"], "whole");

  // A path names one file, and a file that is listed stays where it is.
  let to = json!({ "catalog": { "id": catalog, "folder": "north" } });
  let send = |name: &str, text: &[u8], replace: bool| -> Result<Value, Box<dyn Error>> {
    let (id, _) = open(&format!("{name} {}", tries.get()), text)?;
    assert_eq!(put(&id, 0, text, session)?.0, 200);
    let files = json!([file(&id, name, text)]);
    Ok(finish_as(to.clone(), claim.clone(), files, replace)?[0].clone())
  };
  let sizes = json!([
    { "name": "old/song.txt", "size": song.len() },
    { "name": "old/song.txt", "size": 1 },
    { "name": "new.txt", "size": 1 },
  ]);
  let checked = run("checkArrivals", json!({ "to": to, "files": sizes }))?;
  assert_eq!(checked, json!(["same", "other", "free"]));
  for replace in [false, true] {
    let moved = send("copy.txt", &song, replace)?;
    assert_eq!(moved, json!({ "there": "north/old/song.txt" }));
  }
  assert!(send("old/song.txt", b"new words", false)?["error"].is_string());
  let next = send("old/song.txt", b"new words", true)?;
  let inside = json!({ "catalog": catalog, "path": "north/old" });
  let listed = run("catalogFolder", inside)?;
  assert_eq!(
    listed["files"].as_array().map(Vec::len),
    Some(1),
    "{listed}"
  );
  assert_eq!(listed["files"][0]["content"], next["content"]);

  // Into a publish folder, where nothing is replaced.
  let to = json!({ "publishFolder": { "path": shared, "folder": "new" } });
  let sent = |name: &str| -> Result<Value, Box<dyn Error>> {
    let (id, here) = open(name, &other)?;
    if here == 0 {
      assert_eq!(put(&id, 0, &other, session)?.0, 200);
    }
    finish(to.clone(), claim.clone(), json!([file(&id, name, &other)]))
  };
  assert_eq!(sent("deep/other.txt")?[0]["error"], Value::Null);
  let there = Path::new(shared).join("new/deep/other.txt");
  assert_eq!(fs::read(&there)?, other);
  let held = run(
    "folderInside",
    json!({ "folder": shared, "path": "new/deep" }),
  )?;
  assert_eq!(held["files"][0]["license"], "CC0-1.0");
  fs::write(&there, "the publisher's own words")?;
  assert!(sent("deep/other.txt")?[0]["error"].is_string());
  assert!(sent(".hidden")?[0]["error"].is_string());
  assert_eq!(fs::read(&there)?, b"the publisher's own words");
  Ok(())
}

/// Files of the folders the operator named: the page lists them, brings them
/// to the person and takes theirs, moves and deletes them, and learns what
/// stayed as it was.
fn check_files(base: &str, session: &str, run: Run<'_>, shared: &str, work: &Path) -> TestResult {
  let plain = work.join("plain");
  fs::create_dir_all(plain.join("đồ cũ"))?;
  for name in ["b.txt", "M.txt", "đồ cũ/c.txt"] {
    fs::write(plain.join(name), name)?;
  }
  let list = |root: &Path, path: &str| run("listFiles", json!({ "root": root, "path": path }));
  assert!(list(&plain, "").is_err(), "nobody named the folder");
  run(
    "setOptions",
    json!({ "options": { "files.folders": [plain] } }),
  )?;
  let roots = run("fileRoots", Value::Null)?;
  assert_eq!(roots[0]["path"], shared);
  assert_eq!(roots[0]["publishes"]["name"], "Sóng");
  assert_eq!(roots[0]["publishes"]["onDelete"], "keep");
  assert_eq!(
    roots[1],
    json!({ "path": plain, "publishes": null, "error": null })
  );
  let names = |page: &Value, kind: &str| -> Vec<String> {
    let list = page[kind].as_array().map(Vec::as_slice).unwrap_or_default();
    let names = list.iter().filter_map(|one| one["name"].as_str());
    names.map(String::from).collect()
  };
  let top = list(&plain, "")?;
  assert_eq!(names(&top, "folders"), ["đồ cũ"]);
  assert_eq!(names(&top, "files"), ["b.txt", "M.txt"]);
  assert_eq!(
    (&top["files"][0]["size"], &top["next"]),
    (&json!(5), &json!(null))
  );

  // A download needs the session, and leads nowhere else.
  let agent: ureq::Agent = ureq::Agent::config_builder()
    .http_status_as_error(false)
    .build()
    .into();
  let get = |path: &str, cookie: &str| -> Result<(u16, String), Box<dyn Error>> {
    let mut answer = agent
      .get(format!("{base}/api/folder-files"))
      .query("root", plain.to_string_lossy())
      .query("path", path)
      .header("Cookie", cookie)
      .call()?;
    let text = answer.body_mut().read_to_string()?;
    Ok((answer.status().as_u16(), text))
  };
  assert_eq!(
    get("đồ cũ/c.txt", session)?,
    (200, "đồ cũ/c.txt".to_string())
  );
  assert_eq!(get("đồ cũ/c.txt", "none")?.0, 401);
  for path in ["../recovery.key", "đồ cũ", "gone.txt"] {
    assert_eq!(get(path, session)?.0, 422, "{path}");
  }

  let ended = |job: Value| -> Result<Value, Box<dyn Error>> {
    for _ in 0..600 {
      let answer = run("uploadJob", job.clone())?;
      if !answer["files"].is_null() {
        return Ok(answer["files"].clone());
      }
      std::thread::sleep(Duration::from_millis(50));
    }
    Err("the job did not end".into())
  };
  // A file from another computer goes into a folder that publishes nothing.
  let opened = run("openUpload", json!({ "key": "to a folder", "size": 4 }))?;
  let id = opened["id"].as_str().ok_or("no id")?;
  let put = agent
    .put(format!("{base}/api/uploads/{id}/0"))
    .header("Cookie", session)
    .send(&b"sent"[..])?;
  assert_eq!(put.status().as_u16(), 200);
  let to = json!({ "folder": { "path": plain, "folder": "new" } });
  let files = json!([{ "id": id, "name": "deep/sent.txt", "size": 4 }]);
  let claim = json!({ "license": "CC0-1.0" });
  let sent = json!({ "to": to, "claim": claim, "files": files, "attempt": "1" });
  let refused = ended(run("finishUploads", sent)?)?;
  assert!(refused[0]["error"].is_string(), "{refused}");
  let sent = json!({ "to": to, "files": files, "attempt": "2" });
  assert_eq!(ended(run("finishUploads", sent)?)?, json!([{}]));
  assert_eq!(fs::read(plain.join("new/deep/sent.txt"))?, b"sent");
  let files = json!([
    { "name": "deep/sent.txt", "size": 4 },
    { "name": "deep/sent.txt", "size": 5 },
    { "name": "deep", "size": 4 },
    { "name": "../../recovery.key", "size": 4 },
  ]);
  let there = run("checkArrivals", json!({ "to": to, "files": files }))?;
  assert_eq!(there, json!(["same", "other", "other", "free"]));

  run(
    "makeFolder",
    json!({ "root": plain, "path": "new/thư mục" }),
  )?;
  let name = json!({ "root": plain, "path": "b.txt", "name": "bê.txt" });
  run("renameFile", name)?;
  let measured = run(
    "measureFiles",
    json!({ "root": plain, "paths": ["new", "bê.txt"] }),
  )?;
  assert_eq!(
    measured,
    json!({ "files": 2, "folders": 3, "bytes": 9, "published": 0 })
  );

  // Into the publish folder, whose files the node serves from there.
  fs::write(plain.join("bê.txt.kimquy.toml"), "license = \"MIT\"\n")?;
  let paths = json!(["bê.txt", "gone.txt", "bê.txt.kimquy.toml", "M.txt"]);
  let to = json!({ "root": shared, "folder": "songs" });
  let moving = json!({ "root": plain, "paths": paths, "to": to, "attempt": "1" });
  let moved = ended(run("moveFiles", moving.clone())?)?;
  assert!(moved[1]["error"].is_string(), "{moved}");
  assert_eq!(
    (&moved[0], &moved[2], &moved[3]),
    (&json!({}), &json!({}), &json!({}))
  );
  // Asked again after an answer was lost, it is not done again.
  assert_eq!(ended(run("moveFiles", moving)?)?, moved);
  let mut songs = Value::Null;
  for _ in 0..600 {
    songs = list(Path::new(shared), "songs")?;
    if songs["files"].as_array().is_some_and(|files| {
      files
        .iter()
        .any(|f| f["name"] == "bê.txt" && f["content"].is_string())
    }) {
      break;
    }
    std::thread::sleep(Duration::from_millis(50));
  }
  let shown = names(&songs, "files");
  assert!(shown.contains(&"bê.txt.kimquy.toml".to_string()), "{songs}");
  let served = json!({ "root": shared, "paths": ["songs/bê.txt"] });
  assert_eq!(run("measureFiles", served)?["published"], 1, "{songs}");

  let gone = json!({ "root": plain, "paths": ["new", "đồ cũ"], "attempt": "1" });
  assert_eq!(ended(run("deleteFiles", gone)?)?, json!([{}, {}]));
  assert_eq!(fs::read_dir(&plain)?.count(), 0);
  let own = json!({ "root": shared, "paths": [""], "attempt": "1" });
  assert!(ended(run("deleteFiles", own)?)?[0]["error"].is_string());
  assert!(Path::new(shared).is_dir());
  Ok(())
}

fn check(places: &Places, host: &Elsewhere, work: &Path, base: &str, token: &str) -> TestResult {
  // A page's address is a path of the interface, so loading it again works.
  let page = format!("{base}/catalog/{}", "0".repeat(64));
  let page = ureq::get(&page).call()?.into_body().read_to_string()?;
  assert_eq!(page, "the interface");

  let call = format!("{base}/api/call");
  let overview = json!({ "method": "overview" });
  assert_eq!(send(&call, None, &overview)?.0, 401);
  let session = format!("{base}/api/session");
  assert_eq!(
    send(&session, None, &json!({ "token": "0".repeat(64) }))?.0,
    401
  );

  let (status, cookie, _) = send(&session, None, &json!({ "token": token }))?;
  assert_eq!(status, 200);
  let cookie = cookie.ok_or("no session cookie")?;
  assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
  assert!(
    !cookie.contains(token),
    "the cookie does not tell the token"
  );
  let session = cookie.split(';').next().ok_or("an empty cookie")?;
  let ask = |body: Value| -> Result<(u16, Value), Box<dyn Error>> {
    let (status, _, answer) = send(&call, Some(session), &body)?;
    Ok((status, answer))
  };

  let key = work.join("recovery.key");
  let new = json!({ "name": "Sóng", "contact": "takedown@example.org", "recoveryOut": key });
  let (_, created) = ask(json!({ "method": "createCatalog", "params": new }))?;
  let catalog = created["id"].as_str().ok_or("no catalog")?;
  let text = "Sóng bắt đầu từ gió.\n".repeat(2000);
  let file = work.join("sóng biển.txt");
  fs::write(&file, &text)?;
  let new = json!({ "catalog": catalog, "file": file, "license": "CC0-1.0" });
  let (status, published) = ask(json!({ "method": "publishFile", "params": new }))?;
  assert_eq!(status, 200, "{published}");
  let content = published["content"].as_str().ok_or("no file")?;

  let (_, shown) = ask(overview)?;
  assert_eq!(shown["catalogs"][0]["name"], "Sóng");
  assert_eq!(shown["catalogs"][0]["entries"], 1);
  let (_, files) = ask(json!({ "method": "files", "params": { "catalog": catalog } }))?;
  assert_eq!(files["files"][0]["held"], "whole");
  let top = json!({ "method": "catalogFolder", "params": { "catalog": catalog } });
  let (_, top) = ask(top)?;
  assert_eq!(top["files"][0]["content"], content);
  assert_eq!((&top["folders"], &top["next"]), (&json!([]), &json!(null)));

  // The page changes what the catalog says, lets another node publish in it
  // and stops it again.
  let run = |method: &str, params: Value| -> Result<Value, Box<dyn Error>> {
    let (status, answer) = ask(json!({ "method": method, "params": params }))?;
    if status == 200 {
      Ok(answer)
    } else {
      Err(format!("{method}: {status} {answer}").into())
    }
  };
  run(
    "editCatalog",
    json!({ "catalog": catalog, "description": "Thơ" }),
  )?;
  let other = "ab".repeat(32);
  run(
    "addSigner",
    json!({ "catalog": catalog, "key": other, "label": "laptop" }),
  )?;
  let details = run("details", json!({ "catalog": catalog }))?;
  assert_eq!(
    (&details["name"], &details["description"], &details["owned"]),
    (&json!("Sóng"), &json!("Thơ"), &json!(true))
  );
  assert_eq!(details["signers"][1]["label"], "laptop");
  assert_eq!(details["signers"][0]["thisNode"], true);
  run("revokeSigner", json!({ "catalog": catalog, "key": other }))?;
  let next = work.join("next.key");
  run(
    "recoverCatalog",
    json!({ "catalog": catalog, "recovery": key, "recoveryOut": next }),
  )?;

  // The new recovery key counts as backed up once the page shows a copy.
  let checked = |keys: &Value| keys["catalogs"][0]["recovery"]["checked"].clone();
  assert_eq!(checked(&run("keys", Value::Null)?), Value::Null);
  let copy = json!({ "catalog": catalog, "recovery": next });
  run("checkRecoveryKey", copy)?;
  assert!(checked(&run("keys", Value::Null)?).is_u64());

  // Keys travel between the page and the node without a file on its machine.
  let new = |name: &str| json!({ "name": name, "contact": "takedown@example.org" });
  let made = run("createCatalog", new("Gió"))?;
  let named = |id: &Value| -> Result<Value, Box<dyn Error>> {
    let keys = run("keys", Value::Null)?;
    let all = keys["catalogs"].as_array().ok_or("no list")?;
    let found = all.iter().find(|one| one["id"] == *id);
    Ok(found.ok_or("not listed")?["recovery"].clone())
  };
  let first = named(&made["id"])?;
  assert_eq!(
    (&first["checked"], &first["file"]),
    (&Value::Null, &Value::Null)
  );
  let kept = json!({ "data": made["recoveryKey"] });
  let mut shared = new("Mây");
  shared["recovery"] = kept.clone();
  let second = run("createCatalog", shared)?;
  assert_eq!(
    second["recoveryKey"],
    Value::Null,
    "the person has this one"
  );
  let (first, other) = (named(&made["id"])?, named(&second["id"])?);
  assert_eq!(first["key"], other["key"]);
  // A key that was sent is there, for every catalog it serves.
  assert!(first["checked"].is_u64() && other["checked"].is_u64());
  let copy = json!({ "catalog": made["id"], "recovery": kept });
  run("checkRecoveryKey", copy.clone())?;
  let next = run("recoverCatalog", copy.clone())?;
  assert!(next["recoveryKey"].is_string());
  assert!(run("checkRecoveryKey", copy).is_err(), "a spent key");

  // A person picks the place of a file that is not there yet.
  fs::create_dir(work.join("thư mục"))?;
  let picked = run("browse", json!({ "path": work.join("chưa có.key") }))?;
  let names = |kind: &str| -> Vec<&str> {
    let list = picked[kind].as_array().map(Vec::as_slice);
    let entries = list.unwrap_or_default().iter();
    entries.filter_map(|entry| entry["name"].as_str()).collect()
  };
  assert_eq!(picked["path"], json!(work));
  assert!(names("folders").contains(&"thư mục"));
  assert!(names("files").contains(&"sóng biển.txt"));

  let new = |kind: &str| {
    json!({
      "kind": kind, "name": kind, "contact": "takedown@example.org",
      "recoveryOut": work.join(kind),
    })
  };
  let directory = run("createCatalog", new("directory"))?["id"].clone();
  run(
    "listCatalog",
    json!({ "directory": directory, "catalog": catalog }),
  )?;
  let listed = run("entries", json!({ "catalog": directory }))?;
  assert_eq!(listed["entries"][0]["name"], "Sóng");
  run(
    "unlistCatalog",
    json!({ "directory": directory, "catalog": catalog }),
  )?;
  let blocklist = run("createCatalog", new("blocklist"))?["id"].clone();
  run(
    "block",
    json!({ "blocklist": blocklist, "content": content, "reason": "legal" }),
  )?;
  assert_eq!(run("entries", json!({ "catalog": blocklist }))?["total"], 1);
  run(
    "unblock",
    json!({ "blocklist": blocklist, "content": content }),
  )?;

  let url = format!("{base}/api/files/{content}");
  assert!(
    ureq::get(&url).call().is_err(),
    "a download needs the session"
  );
  let mut answer = ureq::get(&url).header("Cookie", session).call()?;
  let named = answer.headers()["content-disposition"]
    .to_str()?
    .to_string();
  assert!(named.starts_with("attachment;"), "{named}");
  assert_eq!(answer.body_mut().read_to_string()?, text);

  run(
    "unpublishFile",
    json!({ "catalog": catalog, "content": content, "reason": "error" }),
  )?;
  let files = run("files", json!({ "catalog": catalog }))?;
  assert_eq!(files["files"], json!([]));

  // A file goes to a folder of the catalog.
  let new = json!({
    "catalog": catalog, "file": file, "folder": "poems/sea", "license": "CC0-1.0"
  });
  run("publishFile", new)?;
  let inside = |path: &str| run("catalogFolder", json!({ "catalog": catalog, "path": path }));
  assert_eq!(inside("poems")?["folders"][0]["name"], "sea");
  assert_eq!(
    inside("poems/sea")?["files"][0]["path"],
    "poems/sea/sóng biển.txt"
  );

  // Files of a publish folder wait until the page declares their license.
  let shared = work.join("shared");
  fs::create_dir_all(shared.join("songs"))?;
  for name in ["songs/a.txt", "songs/b.txt", "c.txt"] {
    fs::write(shared.join(name), name)?;
  }
  run(
    "addFolder",
    json!({ "path": shared, "catalog": catalog, "into": "shared" }),
  )?;
  let into = || -> Result<Value, Box<dyn Error>> {
    let (_, folders) = ask(json!({ "method": "folders" }))?;
    Ok(folders[0]["into"].clone())
  };
  assert_eq!(into()?, "shared");
  let claim = |id: &str| json!({ "license": id, "attribution": "Nguyễn Du" });
  let declare = |paths: Value, claim: Value| {
    let params = json!({ "folder": shared, "paths": paths, "claim": claim });
    run("declareLicense", params)
  };
  assert!(declare(json!(["c.txt"]), json!({ "license": "public-domain" })).is_err());
  let changed = declare(json!(["songs", "c.txt"]), claim("CC-BY-4.0"))?;
  assert_eq!(
    (&changed["files"], &changed["folders"]),
    (&json!(1), &json!(1))
  );
  let held = run("folderInside", json!({ "folder": shared, "path": "songs" }))?;
  assert_eq!(
    held["files"][0],
    json!({ "name": "a.txt", "license": "CC-BY-4.0", "by": "folder", "folder": "songs" })
  );
  run("placeFolder", json!({ "path": shared, "into": "" }))?;
  assert_eq!(into()?, "");
  // The license of all of it is in the configuration file.
  declare(json!([""]), claim("CC-BY-SA-4.0"))?;
  let held = run("folderInside", json!({ "folder": shared }))?;
  assert_eq!(held["license"], "CC-BY-SA-4.0");
  assert_eq!(held["files"][0]["license"], "CC-BY-4.0");
  assert_eq!(held["folders"][0]["license"], "CC-BY-4.0");

  let shared_folder = shared.to_str().ok_or("a path")?;
  check_uploads(base, session, &run, catalog, shared_folder)?;
  check_files(base, session, &run, shared_folder, work)?;

  // A setting the node would refuse changes nothing.
  let options = |value: Value| json!({ "method": "setOptions", "params": { "options": value } });
  let (status, refused) = ask(options(json!({ "serve.peer_rate": "fast" })))?;
  assert_eq!(status, 422);
  assert!(
    refused["error"]
      .as_str()
      .is_some_and(|e| e.contains("serve.peer_rate"))
  );
  let before = fs::read_to_string(&places.config)?;
  assert!(!before.contains("peer_rate"), "{before}");
  // The running node takes a live option at once, and one it reads as it
  // starts waits until someone restarts the node.
  let (_, changed) = ask(options(json!({ "serve.peer_rate": 1000 })))?;
  assert_eq!(changed, json!({ "effect": "live", "restart": [] }));
  let written = fs::read_to_string(&places.config)?;
  assert!(written.contains("peer_rate = 1000"), "{written}");
  let (_, changed) = ask(options(json!({ "network.dht_per_range": 5 })))?;
  assert_eq!(
    changed,
    json!({ "effect": "restartNeeded", "restart": ["network.dht_per_range"] })
  );
  assert_eq!(
    host.restarts.load(Ordering::Relaxed),
    0,
    "a change does not restart the node"
  );
  let (status, _) = ask(json!({ "method": "restart" }))?;
  assert_eq!(status, 200);
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_browser_with_the_token_publishes_reads_and_changes_settings() -> TestResult {
  let store = tempfile::tempdir()?;
  let work = tempfile::tempdir()?;
  let config = work.path().join("kimquy.toml");
  fs::write(
    &config,
    "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n",
  )?;
  let node = Node::start(store.path(), NodeConfig::load(&config)?).await?;
  let restarts = node.restart_requests();
  let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
  let running = tokio::spawn(node.run_until(
    Duration::from_secs(3600),
    async {
      let _ = stopped.await;
    },
    |_| {},
  ));
  let places = Places {
    store: store.path().to_path_buf(),
    config,
  };
  let interface = tempfile::tempdir()?;
  fs::write(interface.path().join("index.html"), "the interface")?;
  let host = Arc::new(Elsewhere::default());
  let token = http::access_token(store.path())?;
  assert_eq!(http::access_token(store.path())?, token, "it is made once");
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
  let base = format!("http://{}", listener.local_addr()?);
  let router = http::router(
    Api::new(places.clone(), Arc::clone(&host) as Arc<dyn Host>),
    &token,
    Some(interface.path().into()),
  );
  let serving = tokio::spawn(http::serve(listener, router, std::future::pending()));

  let folder = work.path().to_path_buf();
  let checked_host = Arc::clone(&host);
  let checked = tokio::task::spawn_blocking(move || {
    check(&places, &checked_host, &folder, &base, &token).map_err(|e| e.to_string())
  })
  .await?;
  checked?;
  tokio::time::timeout(Duration::from_secs(5), restarts.notified())
    .await
    .map_err(|_| "the program that runs the node is not asked to restart it")?;
  serving.abort();
  let _ = stop.send(());
  running.await??;
  Ok(())
}
