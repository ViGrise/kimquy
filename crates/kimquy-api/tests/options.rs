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
fn values_are_checked_as_they_are_typed_and_change_nothing() -> Result<(), Box<dyn Error>> {
  let work = tempfile::tempdir()?;
  let config = work.path().join("kimquy.toml");
  let text = "[web]\nlisten = \"127.0.0.1:1\"\n";
  fs::write(&config, text)?;
  let places = Places {
    store: work.path().join("store"),
    config: config.clone(),
  };
  let api = Api::new(places, Arc::new(Idle));
  let check = |name: &str, value: Value| -> Result<Value, Box<dyn Error>> {
    let options = json!({ "method": "checkOptions", "params": { "options": { name: value } } });
    Ok(api.call(serde_json::from_value(options)?)?["error"].clone())
  };
  assert_eq!(check("log.keep", json!(30))?, Value::Null);
  assert_eq!(check("web.listen", Value::Null)?, Value::Null);
  assert_eq!(
    check("log.keep", json!("many"))?,
    "log.keep must be a whole number of at least 1"
  );
  // A value may be good alone and wrong beside another option.
  let taken = check("guest.listen", json!("127.0.0.1:1"))?;
  assert!(taken.as_str().is_some_and(|why| why.contains("web.listen")));
  assert_eq!(fs::read_to_string(&config)?, text);
  Ok(())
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
