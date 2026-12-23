//! Files shown and changed for the person who runs the node: nothing outside
//! the folders they named, nothing of the node itself, and every file keeps
//! its license where it goes.

mod common;

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use kimquy_catalog::{CatalogId, PublisherParams, Record};
use kimquy_erasure::CodingParams;
use kimquy_node::{
  FileRoots, FileSettings, FilesPage, Node, NodeConfig, Reply, Request, SettledBy,
};

type TestResult = Result<(), Box<dyn Error>>;

/// A node with the publish folders `one` and `two`, of a catalog each, in the
/// plain folder `home`, which holds the node's store and configuration too.
struct Home {
  _work: tempfile::TempDir,
  home: PathBuf,
  node: Node,
  catalogs: [CatalogId; 2],
}

impl Home {
  /// `folders` has the lines after `catalog` of each `[[folder]]` table.
  async fn new(folders: [&str; 2]) -> Result<Self, Box<dyn Error>> {
    let work = tempfile::tempdir()?;
    let home = work.path().join("home");
    let store = home.join("store");
    for folder in ["one", "two", "plain"] {
      fs::create_dir_all(home.join(folder))?;
    }
    let network = "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n";
    let node = Node::start(&store, NodeConfig::parse(network)?).await?;
    let create = |name: &str| {
      let coding = PublisherParams {
        coding: Some(CodingParams::new(2, 2)?),
        ..PublisherParams::default()
      };
      let key = work.path().join(format!("{name}.key"));
      let created = node
        .publisher()
        .create_catalog(name, "takedown@example.org", coding, &key);
      Ok::<_, Box<dyn Error>>(created?)
    };
    let catalogs = [create("One")?, create("Two")?];
    let mut text = format!("{network}\n[files]\nfolders = [{:?}]\n", home);
    for ((name, catalog), lines) in ["one", "two"].iter().zip(&catalogs).zip(folders) {
      let path = home.join(name);
      text += &format!("\n[[folder]]\npath = {path:?}\ncatalog = \"{catalog}\"\n{lines}\n");
    }
    let config = home.join("kimquy.toml");
    fs::write(&config, text)?;
    node.reload(NodeConfig::load(&config)?).await?;
    Ok(Self {
      _work: work,
      home,
      node,
      catalogs,
    })
  }

  fn at(&self, path: &str) -> PathBuf {
    self.home.join(path)
  }

  fn write(&self, path: &str) -> TestResult {
    let at = self.at(path);
    fs::create_dir_all(at.parent().ok_or("no folder")?)?;
    // The files differ in content alone, so nothing tells them apart by size.
    let (_, name) = path.rsplit_once('/').unwrap_or(("", path));
    Ok(fs::write(at, format!("{name:<40}\n").repeat(20))?)
  }

  fn ask(&self, request: Request) -> Result<Reply, Box<dyn Error>> {
    Ok(self.node.commands().apply(request)?)
  }

  /// Asks for a change, and fails when a file stays as it is.
  fn change(&self, request: Request) -> TestResult {
    match self.ask(request)? {
      Reply::Changed(files) => Ok(files.into_iter().collect::<Result<_, _>>()?),
      other => Err(format!("{other:?}").into()),
    }
  }

  fn list(&self, root: &str, path: &str) -> Result<FilesPage, Box<dyn Error>> {
    let root = self.at(root);
    let path = path.into();
    match self.ask(Request::ListFiles {
      root,
      path,
      skip: 0,
    })? {
      Reply::FilesPage(page) => Ok(page),
      other => Err(format!("{other:?}").into()),
    }
  }

  fn rename(&self, root: &str, path: &str, name: &str) -> TestResult {
    self.change(Request::RenameFile {
      root: self.at(root),
      path: path.into(),
      name: name.into(),
    })
  }

  fn go(&self, from: (&str, &[&str]), to: (&str, &str)) -> TestResult {
    self.change(Request::MoveFiles {
      root: self.at(from.0),
      paths: from.1.iter().map(ToString::to_string).collect(),
      to: self.at(to.0),
      folder: to.1.into(),
    })
  }

  fn delete(&self, root: &str, path: &str) -> TestResult {
    self.change(Request::DeleteFiles {
      root: self.at(root),
      paths: vec![path.into()],
    })
  }

  fn declare(&self, folder: &str, name: &str, license: &str, credit: Option<&str>) -> TestResult {
    self.ask(Request::Declare {
      folder: self.at(folder),
      names: vec![name.into()],
      settings: Some(FileSettings {
        license: Some(license.into()),
        attribution: credit.map(Into::into),
        ..FileSettings::default()
      }),
      replace: false,
    })?;
    Ok(())
  }

  /// Scans the folders, and returns the files of each catalog.
  async fn scanned(&self) -> Result<[BTreeMap<String, Record>; 2], Box<dyn Error>> {
    for report in self.node.upkeep().await?.folders {
      assert_eq!(report.error, None);
      assert_eq!(report.skipped.first, [""; 0]);
    }
    let listed = |catalog| -> Result<BTreeMap<String, Record>, Box<dyn Error>> {
      let view = common::view(self.node.catalogs(), catalog)?;
      let records = view.iter().map(|(_, visible)| visible.entry.clone());
      Ok(
        records
          .map(|record| (record.path.clone(), record))
          .collect(),
      )
    };
    Ok([listed(&self.catalogs[0])?, listed(&self.catalogs[1])?])
  }
}

/// The license of each file.
fn licenses(of: &BTreeMap<String, Record>) -> Vec<(&str, &str)> {
  let of = of.iter();
  of.map(|(path, record)| (path.as_str(), record.license.id()))
    .collect()
}

fn names(folder: &Path) -> Result<Vec<String>, Box<dyn Error>> {
  let mut names = Vec::new();
  for entry in fs::read_dir(folder)? {
    names.push(entry?.file_name().to_string_lossy().into_owned());
  }
  names.sort();
  Ok(names)
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_outside_the_named_folders_can_be_reached() -> TestResult {
  let of = Home::new(["", ""]).await?;
  of.write("plain/a.txt")?;
  of.write("plain/.hidden/b.txt")?;
  of.write("one/c.txt")?;
  let outside = of.home.join("../outside");
  fs::create_dir(&outside)?;
  fs::write(outside.join("secret.txt"), "secret")?;
  #[cfg(unix)]
  std::os::unix::fs::symlink(&outside, of.at("plain/link"))?;

  // The store and the configuration file are not shown, hidden names and
  // links are not either.
  let top = of.list("", "")?;
  let folders: Vec<_> = top.folders.iter().map(|f| f.name.as_str()).collect();
  assert_eq!((folders, top.files.len()), (vec!["one", "plain", "two"], 0));
  assert_eq!(of.list("", "plain")?.files.len(), 1);
  assert!(of.list("", "plain")?.folders.is_empty());

  let full = outside.join("secret.txt").to_string_lossy().into_owned();
  let mut unreachable = vec![
    "../outside/secret.txt",
    "plain/../../outside/secret.txt",
    "plain/./a.txt",
    "plain//a.txt",
    "/plain/a.txt",
    "plain/.hidden/b.txt",
    "store",
    "store/node.key",
    "kimquy.toml",
    &full,
  ];
  if cfg!(unix) {
    unreachable.extend(["plain/link", "plain/link/secret.txt"]);
  }
  // A system may take names in other letters.
  if of.at("STORE").exists() {
    unreachable.extend(["STORE/node.key", "Kimquy.TOML"]);
  }
  let roots = FileRoots::of(&NodeConfig::load(&of.at("kimquy.toml"))?, &of.at("store"))?;
  assert!(roots.file(&of.at(""), "plain/a.txt").is_ok());
  for path in unreachable {
    assert!(roots.find(&of.at(""), path).is_err(), "{path}");
    assert!(of.list("", path).is_err(), "{path}");
    assert!(of.rename("", path, "new.txt").is_err(), "{path}");
    assert!(of.go(("", &[path]), ("", "plain")).is_err(), "{path}");
    assert!(of.delete("", path).is_err(), "{path}");
    assert!(of.go(("", &["plain/a.txt"]), ("", path)).is_err(), "{path}");
  }
  for name in ["../b.txt", "b/c.txt", ".b", "..", "", "/b"] {
    assert!(of.rename("", "plain/a.txt", name).is_err(), "{name}");
    let path = format!("plain/{name}");
    let made = of.change(Request::MakeFolder {
      root: of.at(""),
      path: path.clone(),
    });
    // A folder in a folder that is missing is not made either.
    assert!(made.is_err(), "{path}");
  }
  let arrived = of.home.join("../arrived");
  let link = if cfg!(unix) { "plain/link/x" } else { ".." };
  for name in ["../b.txt", "store/x", "store", link, ".x", "plain"] {
    fs::write(&arrived, "x")?;
    let put = of.ask(Request::PutFiles {
      root: of.at(""),
      files: vec![(arrived.clone(), name.into())],
    })?;
    assert!(
      matches!(&put, Reply::Arrived(files) if files[0].is_err()),
      "{name} {put:?}"
    );
    assert!(arrived.exists(), "{name}");
  }
  // A folder that is no root cannot be named as one.
  assert!(roots.find(&outside, "secret.txt").is_err());
  assert!(roots.find(&of.at("plain"), "a.txt").is_err());

  // A publish folder stays, and so does what holds one.
  assert!(of.rename("", "one", "uno").is_err());
  assert!(of.delete("", "two").is_err());
  assert!(of.delete("one", "").is_err());
  assert!(of.delete("", "").is_err());
  assert!(of.go(("", &["one"]), ("", "plain")).is_err());

  // Deleting a folder leaves what its links lead to.
  of.delete("", "plain")?;
  assert_eq!(fs::read(outside.join("secret.txt"))?, b"secret");
  assert_eq!(names(&of.home)?, ["kimquy.toml", "one", "store", "two"]);
  assert!(of.at("store/node.key").exists());
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_replaces_nothing_and_one_failure_leaves_the_others() -> TestResult {
  let of = Home::new(["", ""]).await?;
  for name in [
    "plain/a.txt",
    "plain/b.txt",
    "plain/c.txt",
    "plain/to/b.txt",
  ] {
    of.write(name)?;
  }
  fs::write(of.at("plain/to/b.txt"), "another b")?;
  fs::write(of.at("plain/c.txt.kimquy.toml"), "license = \"MIT\"\n")?;
  let moved = of.ask(Request::MoveFiles {
    root: of.at(""),
    paths: ["a.txt", "b.txt", "gone.txt", "c.txt", "to"]
      .map(|name| format!("plain/{name}"))
      .to_vec(),
    to: of.at(""),
    folder: "plain/to".into(),
  })?;
  let Reply::Changed(moved) = moved else {
    return Err(format!("{moved:?}").into());
  };
  let went: Vec<bool> = moved.iter().map(Result::is_ok).collect();
  assert_eq!(went, [true, false, false, true, false]);
  assert_eq!(fs::read(of.at("plain/to/b.txt"))?, b"another b");
  assert_eq!(names(&of.at("plain"))?, ["b.txt", "to"]);
  let there = ["a.txt", "b.txt", "c.txt", "c.txt.kimquy.toml"];
  assert_eq!(names(&of.at("plain/to"))?, there);
  assert!(of.rename("", "plain/to/a.txt", "b.txt").is_err());

  // A license that was left for another file is not taken over.
  fs::write(of.at("plain/to/d.txt.kimquy.toml"), "license = \"MIT\"\n")?;
  assert!(of.rename("", "plain/to/a.txt", "d.txt").is_err());
  of.rename("", "plain/to/c.txt", "C.txt")?;
  let there = [
    "C.txt",
    "C.txt.kimquy.toml",
    "a.txt",
    "b.txt",
    "d.txt.kimquy.toml",
  ];
  assert_eq!(names(&of.at("plain/to"))?, there);

  let measured = of.ask(Request::MeasureFiles {
    root: of.at(""),
    paths: vec!["plain".into()],
  })?;
  let Reply::Measured(measured) = measured else {
    return Err(format!("{measured:?}").into());
  };
  assert_eq!((measured.files, measured.folders), (6, 2));
  of.delete("", "plain/to/C.txt")?;
  assert_eq!(
    names(&of.at("plain/to"))?,
    ["a.txt", "b.txt", "d.txt.kimquy.toml"]
  );
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_moves_in_its_publish_folder_keeps_its_license() -> TestResult {
  let of = Home::new(["on_delete = \"unpublish\"", ""]).await?;
  for name in [
    "songs/a.txt",
    "songs/old/b.txt",
    "songs/own.txt",
    "other/d.txt",
  ] {
    of.write(&format!("one/{name}"))?;
  }
  of.declare("one", "songs", "CC-BY-4.0", Some("Nguyễn Du"))?;
  of.declare("one", "songs/own.txt", "MIT", None)?;
  of.declare("one", "other", "CC0-1.0", None)?;
  let [before, _] = of.scanned().await?;
  assert_eq!(before.len(), 4);
  let content = |page: FilesPage| page.files.iter().map(|f| f.content).collect::<Vec<_>>();
  assert!(
    content(of.list("one", "songs")?)
      .iter()
      .all(Option::is_some)
  );

  // A folder has another name, and a file goes where another license holds.
  of.rename("one", "songs", "music")?;
  of.go(("one", &["music/a.txt", "music/old"]), ("one", "other"))?;
  // One that nobody scanned yet keeps it too.
  of.write("one/music/new.txt")?;
  of.go(("one", &["music/new.txt"]), ("one", ""))?;
  // The node goes on serving the files before it looks again.
  assert!(
    content(of.list("one", "other")?)
      .iter()
      .all(Option::is_some)
  );
  of.write("one/music/later.txt")?;
  let [listed, _] = of.scanned().await?;
  assert_eq!(
    licenses(&listed),
    [
      ("music/later.txt", "CC-BY-4.0"),
      ("music/own.txt", "MIT"),
      ("new.txt", "CC-BY-4.0"),
      ("other/a.txt", "CC-BY-4.0"),
      ("other/d.txt", "CC0-1.0"),
      ("other/old/b.txt", "CC-BY-4.0"),
    ]
  );
  let credit = |path: &str| listed[path].attribution.as_deref();
  assert_eq!(credit("other/old/b.txt"), Some("Nguyễn Du"));
  assert_eq!(credit("new.txt"), Some("Nguyễn Du"));
  assert_eq!(
    listed["other/a.txt"].content_id,
    before["songs/a.txt"].content_id
  );

  // The folder's declaration went with it, so it still covers the folder.
  let inside = of.ask(Request::FolderInside {
    folder: of.at("one"),
    name: "other/old".into(),
  })?;
  let Reply::FolderInside(inside) = inside else {
    return Err(format!("{inside:?}").into());
  };
  assert_eq!(inside.files[0].by, SettledBy::Folder("other/old".into()));

  // A folder made where another one was deleted gets nothing from it.
  of.delete("one", "music")?;
  of.write("one/music/own2.txt")?;
  let [listed, _] = of.scanned().await?;
  assert!(!listed.keys().any(|path| path.starts_with("music")));
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_license_goes_along_into_another_catalog() -> TestResult {
  let of = Home::new([
    "default_license = \"CC-BY-SA-4.0\"\nattribution = \"Lê Lợi\"\non_delete = \"unpublish\"",
    "default_license = \"CC0-1.0\"",
  ])
  .await?;
  for name in [
    "songs/a.txt",
    "songs/old/b.txt",
    "songs/old/own.txt",
    "single.txt",
    "side.txt",
    "stays.txt",
  ] {
    of.write(&format!("one/{name}"))?;
  }
  of.declare("one", "songs/old", "CC-BY-4.0", None)?;
  of.declare("one", "songs/old/own.txt", "MIT", Some("Trần Hưng Đạo"))?;
  // The sidecar has no license, so the publish folder gives it.
  fs::write(of.at("one/side.txt.kimquy.toml"), "title = \"Một bên\"\n")?;
  let [one, _] = of.scanned().await?;
  assert_eq!(one.len(), 6);

  let paths = ["songs", "single.txt", "side.txt"];
  of.go(("one", &paths), ("two", ""))?;
  let [one, two] = of.scanned().await?;
  assert_eq!(licenses(&one), [("stays.txt", "CC-BY-SA-4.0")]);
  assert_eq!(
    licenses(&two),
    [
      ("side.txt", "CC-BY-SA-4.0"),
      ("single.txt", "CC-BY-SA-4.0"),
      ("songs/a.txt", "CC-BY-SA-4.0"),
      ("songs/old/b.txt", "CC-BY-4.0"),
      ("songs/old/own.txt", "MIT"),
    ]
  );
  let credit = |path: &str| two[path].attribution.as_deref();
  assert_eq!(credit("single.txt"), Some("Lê Lợi"));
  assert_eq!(credit("songs/a.txt"), Some("Lê Lợi"));
  assert_eq!(credit("songs/old/own.txt"), Some("Trần Hưng Đạo"));
  assert_eq!(two["side.txt"].title, "Một bên");

  // Out of the publish folders, a file leaves its catalog.
  of.go(("one", &["stays.txt"]), ("", "plain"))?;
  of.write("one/next.txt")?;
  let [one, _] = of.scanned().await?;
  assert_eq!(licenses(&one), [("next.txt", "CC-BY-SA-4.0")]);
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn files_that_arrive_stay_out_of_a_store_in_the_publish_folder() -> TestResult {
  let home = Home::new(["", ""]).await?;
  let around = format!(
    "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n\n[[folder]]\npath = {:?}\ncatalog = \"{}\"\n",
    home.home, home.catalogs[0]
  );
  home.node.reload(NodeConfig::parse(&around)?).await?;
  let arrived = home.at("arrived");
  fs::write(&arrived, "text")?;
  let reply = home.ask(Request::TakeIn {
    folder: home.home.clone(),
    files: vec![(arrived.clone(), "store/keys/planted".into())],
    settings: None,
  })?;
  assert!(matches!(&reply, Reply::Arrived(files) if files[0].is_err()));
  assert!(!home.at("store/keys/planted").exists());
  assert!(arrived.exists());
  Ok(())
}
