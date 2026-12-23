//! Licenses declared for the files and folders of a publish folder: they are
//! kept in the store, follow the files, and leave the folder as it is.

mod common;

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use kimquy_catalog::{CatalogId, PublisherParams, RemovalReason};
use kimquy_erasure::CodingParams;
use kimquy_node::{
  Commands, Declared, FileSettings, FolderReport, Node, NodeConfig, Reply, Request, SettledBy,
};

type TestResult = Result<(), Box<dyn Error>>;

/// A store that publishes the folder `data` in a catalog.
struct Publishing {
  work: tempfile::TempDir,
  data: PathBuf,
  catalog: CatalogId,
  /// The lines after `catalog` in the `[[folder]]` table.
  folder: &'static str,
}

impl Publishing {
  async fn new(folder: &'static str) -> Result<Self, Box<dyn Error>> {
    let work = tempfile::tempdir()?;
    let data = work.path().join("data");
    fs::create_dir_all(&data)?;
    let setup = NodeConfig::parse("[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n")?;
    let node = Node::start(&work.path().join("store"), setup).await?;
    let catalog = node.publisher().create_catalog(
      "Thơ",
      "takedown@example.org",
      PublisherParams {
        coding: Some(CodingParams::new(2, 2)?),
        ..PublisherParams::default()
      },
      &work.path().join("recovery.key"),
    )?;
    node.shutdown().await?;
    Ok(Self {
      work,
      data,
      catalog,
      folder,
    })
  }

  fn config(&self) -> Result<NodeConfig, Box<dyn Error>> {
    Ok(NodeConfig::parse(&format!(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n\n[[folder]]\npath = \"{}\"\ncatalog = \"{}\"\n{}",
      self.data.display(),
      self.catalog,
      self.folder
    ))?)
  }

  fn store(&self) -> PathBuf {
    self.work.path().join("store")
  }

  async fn node(&self) -> Result<Node, Box<dyn Error>> {
    Ok(Node::start(&self.store(), self.config()?).await?)
  }

  /// Starts a node, has it scan the folder, and returns its report and the
  /// license of each path in the catalog.
  async fn scanned(&self) -> Result<(FolderReport, BTreeMap<String, String>), Box<dyn Error>> {
    let node = self.node().await?;
    let report = scan(&node).await?;
    let listed = self.listed(&node)?;
    node.shutdown().await?;
    Ok((report, listed))
  }

  fn listed(&self, node: &Node) -> Result<BTreeMap<String, String>, Box<dyn Error>> {
    let view = common::view(node.catalogs(), &self.catalog)?;
    let records = view.iter().map(|(_, visible)| visible.entry.clone());
    Ok(
      records
        .map(|r| (r.path, r.license.id().to_string()))
        .collect(),
    )
  }

  /// Declares `license`, or drops what was declared, while no node runs.
  fn declare(
    &self,
    names: &[&str],
    license: Option<&str>,
    replace: bool,
  ) -> Result<Declared, Box<dyn Error>> {
    let commands = Commands::open(&self.store(), self.config()?)?;
    let request = Request::Declare {
      folder: self.data.clone(),
      names: names.iter().map(ToString::to_string).collect(),
      settings: license.map(|license| FileSettings {
        license: Some(license.into()),
        ..FileSettings::default()
      }),
      replace,
    };
    match commands.apply(request)? {
      Reply::Declared(declared) => Ok(declared),
      other => Err(format!("{other:?}").into()),
    }
  }

  fn write(&self, name: &str) -> TestResult {
    let path = self.data.join(name);
    fs::create_dir_all(path.parent().unwrap_or(&self.data))?;
    // The files differ in content alone, so nothing tells them apart by size.
    let (_, last) = name.rsplit_once('/').unwrap_or(("", name));
    let line = format!("{last:<40}\n");
    Ok(fs::write(path, line.repeat(20))?)
  }

  fn rename(&self, from: &str, to: &str) -> TestResult {
    let to = self.data.join(to);
    fs::create_dir_all(to.parent().unwrap_or(&self.data))?;
    Ok(fs::rename(self.data.join(from), to)?)
  }
}

async fn scan(node: &Node) -> Result<FolderReport, Box<dyn Error>> {
  let report = node.upkeep().await?.folders.pop().ok_or("no folder")?;
  assert_eq!(report.error, None);
  Ok(report)
}

fn licenses(of: &[(&str, &str)]) -> BTreeMap<String, String> {
  let owned = of.iter().map(|(a, b)| (a.to_string(), b.to_string()));
  owned.collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_moves_without_its_sidecar_keeps_its_license() -> TestResult {
  let to = Publishing::new("default_license = \"CC0-1.0\"\non_delete = \"unpublish\"\n").await?;
  to.write("a.txt")?;
  to.write("b.txt")?;
  let sidecar = "license = \"CC-BY-4.0\"\ntitle = \"Tập hai\"\nhealing.threshold = 3\n";
  fs::write(to.data.join("b.txt.kimquy.toml"), sidecar)?;
  let (_, listed) = to.scanned().await?;
  assert_eq!(
    listed,
    licenses(&[("a.txt", "CC0-1.0"), ("b.txt", "CC-BY-4.0")])
  );

  // Moved and renamed while no node runs.
  to.rename("b.txt", "north/two.txt")?;
  let node = to.node().await?;
  scan(&node).await?;
  let moved = licenses(&[("a.txt", "CC0-1.0"), ("north/two.txt", "CC-BY-4.0")]);
  assert_eq!(to.listed(&node)?, moved);
  let view = common::view(node.catalogs(), &to.catalog)?;
  let two = view
    .iter()
    .map(|(_, visible)| visible.entry.clone())
    .find(|record| record.path == "north/two.txt")
    .ok_or("two.txt is not listed")?;
  assert_eq!(two.title, "Tập hai");
  assert_eq!(two.replication.healing_threshold, Some(3));
  assert_eq!(scan(&node).await?.unchanged, 2);

  // A file edited where it is keeps its declaration.
  fs::write(to.data.join("north/two.txt"), "edited\n".repeat(50))?;
  scan(&node).await?;
  assert!(to.listed(&node)?.contains_key("north/two.txt"));
  assert_eq!(to.listed(&node)?["north/two.txt"], "CC-BY-4.0");

  // The node leaves the forgotten sidecar where it is.
  assert_eq!(
    fs::read_to_string(to.data.join("b.txt.kimquy.toml"))?,
    sidecar
  );
  node.shutdown().await?;
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_left_is_published_again_when_it_comes_back() -> TestResult {
  let to = Publishing::new("default_license = \"CC0-1.0\"\non_delete = \"unpublish\"\n").await?;
  for name in ["a.txt", "b.txt", "keep.txt"] {
    to.write(name)?;
  }
  let node = to.node().await?;
  scan(&node).await?;
  let away = to.work.path().join("b.txt");
  fs::rename(to.data.join("b.txt"), &away)?;
  assert_eq!(scan(&node).await?.left.first, ["b.txt"]);
  assert!(!to.listed(&node)?.contains_key("b.txt"));
  fs::rename(&away, to.data.join("b.txt"))?;
  assert_eq!(scan(&node).await?.published.first, ["b.txt"]);
  assert!(to.listed(&node)?.contains_key("b.txt"));

  // What the publisher removed stays out.
  let a = kimquy_content::ContentId::of_file(&to.data.join("a.txt"))?;
  let publisher = node.publisher();
  publisher.unpublish_file(to.catalog, a, RemovalReason::Other, None)?;
  assert_eq!(scan(&node).await?.skipped.total, 1);
  assert!(!to.listed(&node)?.contains_key("a.txt"));
  node.shutdown().await?;
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_declared_folder_covers_its_files_and_follows_its_name() -> TestResult {
  let to = Publishing::new("").await?;
  for name in ["songs/a.txt", "songs/old/b.txt", "songs/own.txt", "c.txt"] {
    to.write(name)?;
  }
  let (report, _) = to.scanned().await?;
  assert_eq!(report.pending.total, 4);

  to.declare(&["songs/own.txt"], Some("MIT"), false)?;
  let declared = to.declare(&["songs"], Some("CC-BY-4.0"), false)?;
  assert_eq!((declared.files, declared.folders), (0, 1));
  let (report, listed) = to.scanned().await?;
  assert_eq!(report.pending.first, ["c.txt"]);
  assert_eq!(
    listed,
    licenses(&[
      ("songs/a.txt", "CC-BY-4.0"),
      ("songs/old/b.txt", "CC-BY-4.0"),
      ("songs/own.txt", "MIT"),
    ])
  );

  // The folder has another name when the node looks again, with a new file
  // in it, and one file went elsewhere.
  to.rename("songs", "music")?;
  to.rename("music/a.txt", "a.txt")?;
  to.write("music/new.txt")?;
  let (report, listed) = to.scanned().await?;
  assert_eq!(report.pending.first, ["c.txt"]);
  assert_eq!(
    listed,
    licenses(&[
      ("a.txt", "CC-BY-4.0"),
      ("music/new.txt", "CC-BY-4.0"),
      ("music/old/b.txt", "CC-BY-4.0"),
      ("music/own.txt", "MIT"),
    ])
  );

  // Declared again for all that is in it.
  to.declare(&["music"], Some("CC0-1.0"), true)?;
  let (_, listed) = to.scanned().await?;
  assert_eq!(listed["music/own.txt"], "CC0-1.0");
  assert_eq!(listed["music/old/b.txt"], "CC0-1.0");
  assert_eq!(listed["a.txt"], "CC-BY-4.0");

  let names = |folder: &Path| -> Result<Vec<_>, std::io::Error> {
    fs::read_dir(folder)?
      .map(|e| e.map(|e| e.file_name()))
      .collect()
  };
  assert_eq!(
    names(&to.data)?.len(),
    3,
    "the folder holds its files alone"
  );
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_listing_tells_what_gives_each_file_its_license() -> TestResult {
  let to = Publishing::new("").await?;
  for name in ["songs/a.txt", "songs/own.txt", "side.txt", "wait.txt"] {
    to.write(name)?;
  }
  fs::write(
    to.data.join("side.txt.kimquy.toml"),
    "license = \"CC0-1.0\"\n",
  )?;
  to.declare(&["songs"], Some("CC-BY-4.0"), false)?;
  let declared = to.declare(&["side.txt", "songs/own.txt"], Some("MIT"), false)?;
  assert_eq!(declared.files, 1);
  assert_eq!(declared.sidecars.first, ["side.txt"]);
  to.scanned().await?;

  let commands = Commands::open(&to.store(), to.config()?)?;
  let inside = |name: &str| match commands.apply(Request::FolderInside {
    folder: to.data.clone(),
    name: name.into(),
  }) {
    Ok(Reply::FolderInside(inside)) => Ok(inside),
    other => Err(format!("{other:?}")),
  };
  let top = inside("")?;
  let songs = &top.folders[0];
  assert_eq!(
    (songs.name.as_str(), songs.files, songs.own),
    ("songs", 2, 1)
  );
  assert_eq!(songs.license.as_deref(), Some("CC-BY-4.0"));
  let files: Vec<_> = top.files.iter().map(|f| (&*f.name, &f.by)).collect();
  assert_eq!(
    files,
    [
      ("wait.txt", &SettledBy::PublishFolder),
      ("side.txt", &SettledBy::Sidecar)
    ]
  );
  let songs = inside("songs")?;
  let files: Vec<_> = songs
    .files
    .iter()
    .map(|f| (&*f.name, f.license.as_deref(), f.by.clone()))
    .collect();
  assert_eq!(
    files,
    [
      (
        "a.txt",
        Some("CC-BY-4.0"),
        SettledBy::Folder("songs".into())
      ),
      ("own.txt", Some("MIT"), SettledBy::File)
    ]
  );
  assert!(inside("../data").is_err());
  drop(commands);

  // Without a declaration of their own, files follow their folder again.
  assert_eq!(to.declare(&["songs/own.txt"], None, false)?.files, 1);
  let (_, listed) = to.scanned().await?;
  assert_eq!(listed["songs/own.txt"], "CC-BY-4.0");
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn files_go_to_the_folder_of_the_catalog_that_the_publish_folder_names() -> TestResult {
  let mut to = Publishing::new("into = \"tales\"\n").await?;
  to.write("songs/a.txt")?;
  to.write("b.txt")?;
  to.declare(&["songs"], Some("CC-BY-4.0"), false)?;
  to.declare(&["b.txt"], Some("MIT"), false)?;
  let (_, listed) = to.scanned().await?;
  assert_eq!(
    listed,
    licenses(&[("tales/songs/a.txt", "CC-BY-4.0"), ("tales/b.txt", "MIT")])
  );

  // Another folder of the catalog takes the same files under their licenses.
  to.folder = "into = \"/old/tales/\"\n";
  to.write("songs/new.txt")?;
  let (report, listed) = to.scanned().await?;
  assert_eq!(
    (report.published.total, report.into.as_str()),
    (3, "old/tales")
  );
  assert_eq!(
    listed,
    licenses(&[
      ("old/tales/songs/a.txt", "CC-BY-4.0"),
      ("old/tales/songs/new.txt", "CC-BY-4.0"),
      ("old/tales/b.txt", "MIT"),
    ])
  );
  assert_eq!(to.scanned().await?.0.unchanged, 3);
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_declaration_follows_a_moved_publish_folder_and_no_other_shares_it() -> TestResult
{
  let mut to = Publishing::new("").await?;
  to.write("songs/a.txt")?;
  to.declare(&["songs"], Some("CC-BY-4.0"), false)?;
  to.scanned().await?;

  // The publish folder goes to another place while no node runs.
  let moved = to.work.path().join("elsewhere");
  fs::rename(&to.data, &moved)?;
  to.data = moved;
  to.write("songs/b.txt")?;
  let (_, listed) = to.scanned().await?;
  let songs = [("songs/a.txt", "CC-BY-4.0"), ("songs/b.txt", "CC-BY-4.0")];
  assert_eq!(listed, licenses(&songs));

  // A second publish folder with a folder of that name declares its own.
  let second = to.work.path().join("second");
  fs::create_dir_all(second.join("songs"))?;
  fs::write(second.join("songs/c.txt"), "another song\n")?;
  let both = format!(
    "\n[[folder]]\npath = \"{}\"\ncatalog = \"{}\"\ninto = \"second\"\n",
    second.display(),
    to.catalog
  );
  to.folder = both.leak();
  let node = to.node().await?;
  let reports = node.upkeep().await?.folders;
  assert_eq!(reports[1].pending.first, ["songs/c.txt"]);
  assert_eq!(to.listed(&node)?, licenses(&songs));
  node.shutdown().await?;
  Ok(())
}
