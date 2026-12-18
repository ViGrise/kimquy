//! A node reads a file from holders, and from the file's external source,
//! served by a source plugin, once no holder is left.

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use kimquy_catalog::{License, PublisherParams, SourceRef};
use kimquy_content::ContentId;
use kimquy_erasure::CodingParams;
use kimquy_node::{FileInfo, Node, NodeConfig};

type TestResult = Result<(), Box<dyn Error>>;

/// A source plugin whose identifiers are paths of local files.
#[cfg(unix)]
fn file_plugin(folder: &Path) -> Result<PathBuf, Box<dyn Error>> {
  use std::os::unix::fs::PermissionsExt;
  let script = r#"#!/bin/sh
field() { printf '%s\n' "$1" | sed -n "s/.*\"$2\":\"\{0,1\}\([^\",}]*\).*/\1/p"; }
while IFS= read -r line; do
  id=$(field "$line" id)
  case $(field "$line" op) in
    hello) echo '{"version":1,"schemes":["x-file"],"ranges":true}' ;;
    length) echo "{\"length\":$(wc -c < "$id" | tr -d ' ')}" ;;
    read)
      start=$(field "$line" start); end=$(field "$line" end)
      tail -c +$((start + 1)) "$id" | head -c $((end - start)) > "$(field "$line" path)"
      echo '{"ok":true}' ;;
    *) echo '{"error":"unknown request"}' ;;
  esac
done
"#;
  let path = folder.join("kimquy-source-file");
  fs::write(&path, script)?;
  fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
  Ok(path)
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_reader_gets_a_file_from_holders_then_from_its_source() -> TestResult {
  let publisher_folder = tempfile::tempdir()?;
  let reader_folder = tempfile::tempdir()?;
  let work = tempfile::tempdir()?;
  let text = "Nước chảy đá mòn.\n".repeat(40_000).into_bytes();
  let path = work.path().join("tuc-ngu.txt");
  fs::write(&path, &text)?;

  let publisher = Node::start(
    publisher_folder.path(),
    NodeConfig::parse("[network]\nbind = \"127.0.0.1:0\"\n\n[storage]\nquota = \"1 GiB\"\n")?,
  )
  .await?;
  let catalog = publisher.publisher().create_catalog(
    "Tục ngữ",
    "takedown@example.org",
    PublisherParams {
      coding: Some(CodingParams::new(4, 4)?),
      ..PublisherParams::default()
    },
    &work.path().join("recovery.key"),
  )?;
  let content = publisher.publisher().publish_file(
    catalog,
    &path,
    FileInfo {
      path: "tuc-ngu.txt".into(),
      title: "Tục ngữ".into(),
      media_type: None,
      license: License::Spdx("CC0-1.0".into()),
      attribution: None,
      sources: vec![SourceRef {
        scheme: "x-file".into(),
        id: path.to_str().ok_or("path")?.into(),
      }],
    },
  )?;
  publisher.upkeep().await?;

  // A reader that follows the catalog without holding content.
  let reader = Node::start(
    reader_folder.path(),
    NodeConfig::parse(&format!(
      "[network]\nbind = \"127.0.0.1:0\"\nseeds = [\"{}\"]\n\n[sources.x-file]\ncommand = {:?}\nenabled = true\n\n[catalog.\"{catalog}\"]\nstorage.quota = 0\n",
      publisher.network().invite()?,
      file_plugin(work.path())?,
    ))?,
  )
  .await?;
  reader.upkeep().await?;
  let first = work.path().join("first.txt");
  let report = reader.read(content, &first).await?;
  assert_eq!(fs::read(&first)?, text);
  assert!(
    report.from_holders >= 4 && report.from_sources == 0,
    "{report:?}"
  );
  assert!(
    reader.read(content, &first).await.is_err(),
    "an existing file is never overwritten"
  );
  assert!(
    reader
      .read(ContentId([9; 32]), &work.path().join("unlisted"))
      .await
      .is_err()
  );

  publisher.shutdown().await?;
  let second = work.path().join("second.txt");
  let report = reader.read(content, &second).await?;
  assert_eq!(fs::read(&second)?, text);
  assert_eq!(report.from_sources, 1, "{report:?}");
  assert!(!work.path().join("second.txt.kimquy-part").exists());
  reader.shutdown().await?;
  Ok(())
}
