//! A source plugin written as a shell script: shards rebuilt through it
//! match the layout, a plugin that writes the wrong number of bytes is
//! refused, and a plugin that exits is started again.

#![cfg(unix)]

use std::error::Error;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use kimquy_content::CodecChoice;
use kimquy_erasure::{CodingParams, EncodeOptions, LayoutRecord, ShardId, ShardSink, encode_file};
use kimquy_sources::{PluginSource, Source, SourceError, group_shards};

type TestResult = Result<(), Box<dyn Error>>;
type Shards = Vec<Vec<u8>>;

/// A plugin whose identifiers are paths of local files. `before_read` runs
/// before each read, and `count` is the number of bytes it writes, both as
/// shell text.
fn plugin(
  folder: &Path,
  name: &str,
  before_read: &str,
  count: &str,
) -> Result<PathBuf, Box<dyn Error>> {
  let script = format!(
    r#"#!/bin/sh
field() {{ printf '%s\n' "$1" | sed -n "s/.*\"$2\":\"\{{0,1\}}\([^\",}}]*\).*/\1/p"; }}
while IFS= read -r line; do
  id=$(field "$line" id)
  case $(field "$line" op) in
    hello) echo '{{"version":1,"schemes":["x-file"],"ranges":true}}' ;;
    length) echo "{{\"length\":$(wc -c < "$id" | tr -d ' ')}}" ;;
    read)
      {before_read}
      start=$(field "$line" start); end=$(field "$line" end)
      tail -c +$((start + 1)) "$id" | head -c {count} > "$(field "$line" path)"
      echo '{{"ok":true}}' ;;
    *) echo '{{"error":"unknown request"}}' ;;
  esac
done
"#
  );
  let path = folder.join(name);
  fs::write(&path, script)?;
  fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
  Ok(path)
}

struct Keep(Vec<(ShardId, Vec<u8>)>);

impl ShardSink for Keep {
  fn put(&mut self, id: ShardId, shard: &[u8]) -> std::io::Result<()> {
    self.0.push((id, shard.to_vec()));
    Ok(())
  }
}

fn encode(file: &Path, choice: CodecChoice) -> Result<(LayoutRecord, Shards), Box<dyn Error>> {
  let mut keep = Keep(Vec::new());
  let mut options = EncodeOptions {
    coding: CodingParams::new(4, 4)?,
    ..EncodeOptions::default()
  };
  options.compression.choice = choice;
  let encoded = encode_file(file, &file.with_extension("stored"), &options, &mut keep)?;
  let group = keep
    .0
    .into_iter()
    .filter(|(id, _)| id.group == 0)
    .map(|(_, s)| s)
    .collect();
  Ok((encoded.layout, group))
}

#[test]
fn shards_from_a_plugin_match_the_layout() -> TestResult {
  let folder = tempfile::tempdir()?;
  let scratch = folder.path().join("scratch");
  let text_path = folder.path().join("text.txt");
  fs::write(&text_path, "Thuận buồm xuôi gió.\n".repeat(20_000))?;
  let identifier = text_path.to_str().ok_or("path")?;
  let command = plugin(folder.path(), "file-source", "", "$((end - start))")?;
  let source = PluginSource::start("x-file", &command, false, &scratch)?;
  assert_eq!(source.schemes(), vec!["x-file"]);
  assert_eq!(source.length(identifier)?, fs::metadata(&text_path)?.len());

  // Read by range when uncompressed, and whole then encoded again when compressed.
  for choice in [CodecChoice::None, CodecChoice::Zstd] {
    let (layout, expected) = encode(&text_path, choice)?;
    assert_eq!(
      group_shards(&source, identifier, &layout, 0, &scratch)?,
      expected
    );
  }
  assert!(
    fs::read_dir(&scratch)?.next().is_none(),
    "range files are removed"
  );

  // A plugin that writes one byte short is refused.
  let short = plugin(folder.path(), "short-source", "", "$((end - start - 1))")?;
  let short = PluginSource::start("x-short", &short, false, &scratch)?;
  let mut out = Vec::new();
  assert!(matches!(
    short.read(identifier, 0..1000, &mut out),
    Err(SourceError::Unavailable(_))
  ));
  Ok(())
}

#[test]
fn a_plugin_that_exits_is_started_again() -> TestResult {
  let folder = tempfile::tempdir()?;
  let text_path = folder.path().join("text.txt");
  fs::write(&text_path, "Có công mài sắt có ngày nên kim.\n")?;
  let identifier = text_path.to_str().ok_or("path")?;
  // The first program exits at its first read; the next one serves.
  let marker = folder.path().join("exited");
  let exit_once = format!(
    "if [ ! -e '{0}' ]; then touch '{0}'; exit 1; fi",
    marker.display()
  );
  let command = plugin(
    folder.path(),
    "flaky-source",
    &exit_once,
    "$((end - start))",
  )?;
  let source = PluginSource::start("x-file", &command, false, &folder.path().join("scratch"))?;
  let mut out = Vec::new();
  assert!(source.read(identifier, 0..10, &mut out).is_err());
  source.read(identifier, 0..10, &mut out)?;
  assert_eq!(out, "Có công ".as_bytes());
  Ok(())
}
