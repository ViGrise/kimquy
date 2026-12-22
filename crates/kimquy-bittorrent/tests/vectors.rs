//! The torrent a publisher creates, against `tests/vectors/torrent-v1.json`.

use std::error::Error;
use std::path::PathBuf;

use kimquy_bittorrent::torrent_of_file;
use kimquy_content::{BlockSize, ContentId};
use serde_json::Value;

#[test]
fn torrents_match_the_vectors() -> Result<(), Box<dyn Error>> {
  let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/torrent-v1.json");
  let vectors: Value = serde_json::from_str(&std::fs::read_to_string(path)?)?;
  let work = tempfile::tempdir()?;
  for vector in vectors["files"].as_array().ok_or("no files")? {
    let length = vector["length"].as_u64().ok_or("no length")?;
    let bytes: Vec<u8> = (0..length).map(|i| (i % 251) as u8).collect();
    let file = work.path().join("file");
    std::fs::write(&file, &bytes)?;
    let name = ContentId::of_file(&file)?.to_string();
    assert_eq!(name, vector["name"].as_str().ok_or("no name")?);
    let torrent = {
      let piece = vector["piece_length"].as_u64().and_then(BlockSize::new);
      torrent_of_file(&file, &name, piece.ok_or("no piece length")?)?
    };
    assert_eq!(
      torrent.btih(),
      vector["btih"].as_str().ok_or("no btih")?,
      "{length} bytes"
    );
  }
  Ok(())
}
