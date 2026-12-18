//! The source plugin protocol against `tests/vectors/plugin-v1.json`.

use std::error::Error;
use std::path::PathBuf;

use kimquy_sources::SourceError;
use kimquy_sources::plugin::{
  Hello, Request, decode_hello, decode_length, decode_read, decode_reply,
};
use serde_json::Value;

#[test]
fn plugin_messages_match_the_vectors() -> Result<(), Box<dyn Error>> {
  let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/plugin-v1.json");
  let vectors: Value = serde_json::from_str(&std::fs::read_to_string(path)?)?;
  let text = |group: &str, name: &str| {
    vectors[group][name]
      .as_str()
      .unwrap_or_default()
      .to_string()
  };

  let id = "x-example:item/42".to_string();
  assert_eq!(Request::Hello.encode(), text("requests", "hello"));
  assert_eq!(
    Request::Length { id: id.clone() }.encode(),
    text("requests", "length")
  );
  let read = Request::Read {
    id,
    start: 0,
    end: 1 << 20,
    path: "/var/lib/kimquy/tmp/x-example-0.part".into(),
  };
  assert_eq!(read.encode(), text("requests", "read"));

  assert_eq!(
    decode_hello(&text("replies", "hello"))?,
    Hello {
      version: 1,
      schemes: vec!["x-example".into()],
      ranges: true,
    }
  );
  assert_eq!(decode_length(&text("replies", "length"))?, 5 << 20);
  decode_read(&text("replies", "read"))?;
  assert!(matches!(
    decode_reply(&text("replies", "error")),
    Err(SourceError::Unavailable(message)) if message.contains("not in the archive")
  ));
  Ok(())
}
