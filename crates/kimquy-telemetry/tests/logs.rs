//! A program's logs follow the configuration of its node. One test, since a
//! program sets its logs up once.

use std::error::Error;
use std::fs;
use std::path::Path;

use kimquy_telemetry::{Format, TERMINAL_ONLY, setup};

fn written(folder: &Path) -> std::io::Result<String> {
  let mut text = String::new();
  for file in fs::read_dir(folder)? {
    text += &fs::read_to_string(file?.path())?;
  }
  Ok(text)
}

#[test]
fn the_files_follow_the_configuration_of_each_start() -> Result<(), Box<dyn Error>> {
  let place = tempfile::tempdir()?;
  let logs = setup(None, Format::Text)?;
  let follow =
    |folder: &str, level: &str, keep| logs.follow(level, &place.path().join(folder), keep);
  tracing::info!(target: "kimquy_node", "before any node");

  follow("first", "warn", 3);
  tracing::info!(target: "kimquy_node", "too small");
  tracing::warn!(target: "kimquy_node", "worth a line");
  tracing::warn!(target: "iroh", "a library talks");
  tracing::error!(target: TERMINAL_ONLY, "a token");
  let first = written(&place.path().join("first"))?;
  assert!(first.contains("worth a line"), "{first}");
  for left_out in ["before any node", "too small", "a library talks", "a token"] {
    assert!(!first.contains(left_out), "{first}");
  }

  // The person at the terminal sees where the node is, however quiet the log.
  assert!(tracing::enabled!(target: TERMINAL_ONLY, tracing::Level::INFO));

  // Older days go when a new file opens.
  let second = place.path().join("second");
  fs::create_dir(&second)?;
  for day in 1..=4 {
    fs::write(second.join(format!("kimquy.2026-01-0{day}.log")), "old")?;
    std::thread::sleep(std::time::Duration::from_millis(20));
  }
  follow("second", "info", 2);
  tracing::info!(target: "kimquy_node", "after a restart");
  assert!(written(&second)?.contains("after a restart"));
  assert_eq!(fs::read_dir(&second)?.count(), 2);
  assert!(!written(&place.path().join("first"))?.contains("after a restart"));

  follow("third", "info", 0);
  tracing::error!(target: "kimquy_node", "nowhere");
  assert!(!place.path().join("third").exists());
  assert!(!written(&second)?.contains("nowhere"));

  // A folder that cannot be made leaves the program running.
  fs::write(place.path().join("a file"), "")?;
  follow("a file/logs", "info", 2);
  tracing::info!(target: "kimquy_node", "still here");
  Ok(())
}
