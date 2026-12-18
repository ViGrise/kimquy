//! Wire test vectors for fetch requests. A failure means the wire format
//! changed, which needs a new ALPN version and a decision-log entry.

use std::error::Error;
use std::fs;
use std::path::PathBuf;

use kimquy_content::ContentId;
use kimquy_erasure::ShardId;
use kimquy_net::Request;
use serde_json::{Value, json};

fn hex(bytes: &[u8]) -> String {
  bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn fetch_request_vectors_match() -> Result<(), Box<dyn Error>> {
  let requests = [
    ("object", Request::Object([0x11; 32])),
    (
      "shard",
      Request::Shard(ShardId {
        content_id: ContentId([0x22; 32]),
        group: 70_000,
        index: 39,
      }),
    ),
    ("head", Request::Head([0x33; 32])),
  ];
  let mut actual = serde_json::Map::new();
  for (name, request) in requests {
    let bytes = request.encode()?;
    assert_eq!(Request::decode(&bytes)?, request);
    actual.insert(name.into(), Value::String(hex(&bytes)));
  }
  let actual = json!(actual);
  let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/fetch-v1.json");
  let expected: Value = serde_json::from_str(&fs::read_to_string(path)?)?;
  assert_eq!(
    actual,
    expected,
    "actual vectors:\n{}",
    serde_json::to_string_pretty(&actual)?
  );
  Ok(())
}
