//! What the settings show of options the node would not let change.

use std::error::Error;
use std::fs;
use std::sync::Arc;

use kimquy_api::{Api, Call, Host, NodeState, Places, Restart};
use serde_json::{Value, json};

struct Idle;

impl Host for Idle {
  fn state(&self) -> NodeState {
    NodeState::Starting
  }

  fn restart(&self) -> Restart {
    Restart::Needed
  }
}

#[test]
fn a_switch_the_node_would_refuse_to_turn_says_why() -> Result<(), Box<dyn Error>> {
  let work = tempfile::tempdir()?;
  let config = work.path().join("kimquy.toml");
  // A relay-only node has relays only from the public network.
  fs::write(&config, "[network]\naddress = \"relay-only\"\n")?;
  let places = Places {
    store: work.path().join("store"),
    config,
  };
  let api = Api::new(places, Arc::new(Idle));
  let call: Call = serde_json::from_value(json!({ "method": "options", "params": {} }))?;
  let options = api.call(call)?;
  let blocked = |name: &str| -> Result<Value, Box<dyn Error>> {
    let options = options.as_array().ok_or("no list")?;
    let option = options
      .iter()
      .find(|o| o["name"] == name)
      .ok_or("not shown")?;
    Ok(option["blocked"].clone())
  };
  let public = blocked("network.public_network")?;
  assert!(
    public
      .as_str()
      .is_some_and(|why| why.contains("network.relays")),
    "{public}"
  );
  assert_eq!(blocked("audits.enabled")?, Value::Null);
  Ok(())
}
