use super::*;

const CATALOG: &str = "1111111111111111111111111111111111111111111111111111111111111111";

#[test]
fn a_node_joins_the_public_network_unless_its_operator_runs_a_private_one() -> Result<(), NodeError>
{
  let public_relays: Vec<String> = kimquy_net::bootstrap::PUBLIC_RELAYS
    .iter()
    .map(|r| r.to_string())
    .collect();
  let public_seeds: Vec<String> = kimquy_net::bootstrap::PUBLIC_SEEDS
    .iter()
    .map(|s| s.to_string())
    .collect();
  let seed = "seeds.example.org";
  let joined = NodeConfig::parse("")?.net_config([1; 32])?;
  assert_eq!(joined.relays, public_relays);
  assert_eq!(joined.seeds, public_seeds);
  // Seeds the operator names join the public ones; relays it names replace them.
  let own = NodeConfig::parse(&format!(
    "[network]\nseeds = [\"{seed}\"]\nrelays = [\"https://relay.example.org\"]\n"
  ))?
  .net_config([1; 32])?;
  assert_eq!(own.relays, vec!["https://relay.example.org".to_string()]);
  assert_eq!(own.seeds.len(), public_seeds.len() + 1);
  let private = NodeConfig::parse("[network]\npublic_network = false\n")?.net_config([1; 32])?;
  assert!(private.relays.is_empty() && private.seeds.is_empty());
  assert!(private.local_addresses && !joined.local_addresses);
  Ok(())
}

#[test]
fn relay_only_nodes_use_no_source_that_shows_their_address() -> Result<(), NodeError> {
  let catalog: CatalogId = CATALOG.parse()?;
  let relay_only =
    "[network]\naddress = \"relay-only\"\nrelays = [\"https://relay.example.org\"]\n";
  assert!(!NodeConfig::parse(relay_only)?.source_enabled("http", Scope::Catalog(catalog))?);
  assert!(NodeConfig::parse("")?.source_enabled("http", Scope::Catalog(catalog))?);
  // A swarm shows every peer's address, so BitTorrent waits for the operator.
  assert!(!NodeConfig::parse("")?.source_enabled("bittorrent", Scope::Catalog(catalog))?);
  let refused = NodeConfig::parse(&format!(
    "{relay_only}\n[catalog.\"{CATALOG}\"]\nsources.http.enabled = true\n"
  ));
  assert!(refused.is_err());
  // Through a proxy, servers see the proxy's address.
  let proxied = NodeConfig::parse(&format!(
    "{relay_only}\n[sources.http]\nenabled = true\nproxy = \"socks5h://127.0.0.1:9050\"\n"
  ))?;
  assert!(proxied.source_enabled("http", Scope::Catalog(catalog))?);
  let leaking = "[sources.http]\nproxy = \"socks5://127.0.0.1:9050\"\n";
  assert!(NodeConfig::parse(leaking).is_err());
  Ok(())
}

#[test]
fn a_plugin_is_off_until_enabled_and_needs_a_program() -> Result<(), NodeError> {
  let catalog: CatalogId = CATALOG.parse()?;
  let command = "[sources.x-archive]\ncommand = \"/usr/local/bin/kimquy-source-archive\"\n";
  let config = NodeConfig::parse(command)?;
  assert_eq!(config.plugins()?.len(), 1);
  assert!(!config.source_enabled("x-archive", Scope::Catalog(catalog))?);
  let enabled = format!("{command}\n[catalog.\"{CATALOG}\"]\nsources.x-archive.enabled = true\n");
  assert!(NodeConfig::parse(&enabled)?.source_enabled("x-archive", Scope::Catalog(catalog))?);

  let relay_only =
    "[network]\naddress = \"relay-only\"\nrelays = [\"https://relay.example.org\"]\n";
  assert!(NodeConfig::parse(&format!("{relay_only}{enabled}")).is_err());
  let hidden = format!(
    "{relay_only}{command}exposes_address = false\n\n[catalog.\"{CATALOG}\"]\nsources.x-archive.enabled = true\n"
  );
  assert!(NodeConfig::parse(&hidden)?.source_enabled("x-archive", Scope::Catalog(catalog))?);

  let refused = [
    format!("[catalog.\"{CATALOG}\"]\nsources.x-archive.enabled = true\n"),
    "[sources.archive]\ncommand = \"/bin/archive\"\n".to_string(),
    format!("[catalog.\"{CATALOG}\"]\nsources.x-archive.command = \"/bin/archive\"\n"),
  ];
  for text in refused {
    assert!(NodeConfig::parse(&text).is_err(), "accepted:\n{text}");
  }
  Ok(())
}

#[test]
fn a_transport_needs_relay_only_a_program_and_a_bridge_for_every_relay() -> Result<(), NodeError> {
  let config = |address: &str, relays: &str, bridges: &str, command: &str| {
    NodeConfig::parse(&format!(
      "[network]\naddress = \"{address}\"\nrelays = [{relays}]\ntransport = \"obfs4\"\nbridges = [{bridges}]\n{command}"
    ))
  };
  let relay = "\"https://relay.example.org\"";
  let bridge = "\"obfs4 192.0.2.3:443 https://relay.example.org cert=Ab iat-mode=0\"";
  let program = "transport_command = \"/usr/bin/lyrebird\"\n";
  let transport = config("relay-only", relay, bridge, program)?
    .transport()?
    .ok_or("no transport")
    .map_err(|e| config_error(e.into()))?;
  assert_eq!(transport.name, "obfs4");
  assert_eq!(transport.bridges.len(), 1);
  assert!(config("public", relay, bridge, program).is_err());
  assert!(config("relay-only", relay, "", program).is_err());
  assert!(config("relay-only", relay, bridge, "").is_err());
  let other_relay = "\"https://relay.example.org\", \"https://other.example.org\"";
  assert!(config("relay-only", other_relay, bridge, program).is_err());
  assert!(NodeConfig::parse("")?.transport()?.is_none());
  Ok(())
}

#[test]
fn only_open_licenses_replicate_unless_the_operator_opts_in() -> Result<(), NodeError> {
  let config = NodeConfig::parse(&format!(
    "[catalog.\"{CATALOG}\"]\nlicenses.allow = [\"open\", \"LicenseRef-own-work\"]\n"
  ))?;
  let opted: CatalogId = CATALOG.parse()?;
  let other = CatalogId([2; 32]);
  let open = License::Spdx("CC-BY-4.0".into());
  assert!(config.allows(other, &open)?);
  assert!(!config.allows(other, &License::OwnWork)?);
  assert!(!config.allows(other, &License::Unknown)?);
  assert!(config.allows(opted, &License::OwnWork)?);
  assert!(!config.allows(opted, &License::Unknown)?);
  assert!(NodeConfig::parse("[audits]\nenabled = \"no\"\n").is_err());
  Ok(())
}

#[test]
fn the_narrowest_scope_that_sets_an_option_wins() -> Result<(), NodeError> {
  let config = NodeConfig::parse(&format!(
    "[network]\naddress = \"public\"\n\n[storage]\nquota = \"500 GiB\"\n\n[catalog.\"{CATALOG}\"]\nstorage.quota = \"200 GiB\"\n"
  ))?;
  let catalog: CatalogId = CATALOG.parse()?;
  assert_eq!(config.quota(catalog)?, 200 << 30);
  assert_eq!(
    config.get("storage.quota", Scope::Global)?,
    (Value::Number(500 << 30), Origin::Global)
  );
  assert_eq!(
    config.get("network.dht_per_range", Scope::Global)?.1,
    Origin::Default
  );
  assert_eq!(config.subscriptions(), vec![catalog]);
  Ok(())
}

#[test]
fn mistakes_are_refused_when_the_file_loads() {
  let refused = [
    "[network]\nadress = \"public\"\n".to_string(),
    "[network]\naddress = \"hidden\"\n".to_string(),
    "[storage]\nquota = \"lots\"\n".to_string(),
    format!("[catalog.\"{CATALOG}\"]\nnetwork.address = \"relay-only\"\n"),
    "[catalog.\"not-an-id\"]\nstorage.quota = 0\n".to_string(),
    "[network]\npublic_network = false\naddress = \"relay-only\"\n".to_string(),
    "[network]\nseeds = [\"kimquy1:broken\"]\n".to_string(),
  ];
  for text in refused {
    assert!(NodeConfig::parse(&text).is_err(), "accepted:\n{text}");
  }
}

#[test]
fn sizes_read_both_unit_systems() {
  assert_eq!(parse_size("500 GiB"), Some(500 << 30));
  assert_eq!(parse_size("2TB"), Some(2_000_000_000_000));
  assert_eq!(parse_size("1048576"), Some(1 << 20));
  assert_eq!(parse_size("5 GiG"), None);
}

#[test]
fn a_file_table_wins_over_its_catalog_and_the_node() -> Result<(), NodeError> {
  let catalog: CatalogId = CATALOG.parse()?;
  let file: ContentId = "22"
    .repeat(32)
    .parse()
    .map_err(|_| config_error("id".into()))?;
  let other: ContentId = "33"
    .repeat(32)
    .parse()
    .map_err(|_| config_error("id".into()))?;
  let config = NodeConfig::parse(&format!(
    "[bittorrent]\nseed = true\n\n[catalog.\"{CATALOG}\"]\nstorage.pin = \"full\"\n\n[file.\"{file}\"]\nstorage.pin = \"none\"\nbittorrent.seed = false\n"
  ))?;
  assert!(!config.pins_whole_files(Scope::File(Some(catalog), file))?);
  assert!(!config.seeds(Scope::File(Some(catalog), file))?);
  assert!(config.pins_whole_files(Scope::File(Some(catalog), other))?);
  assert!(config.seeds(Scope::File(Some(catalog), other))?);
  assert!(
    NodeConfig::parse(&format!("[file.\"{file}\"]\nstorage.quota = 0\n")).is_err(),
    "an option without a file scope is refused in a file table"
  );
  assert!(
    NodeConfig::parse(&format!(
      "[network]\naddress = \"relay-only\"\nrelays = [\"https://relay.example.org\"]\n\n[file.\"{file}\"]\nbittorrent.seed = true\n"
    ))
    .is_err(),
    "relay-only refuses seeding set for one file too"
  );
  Ok(())
}

#[test]
fn the_example_configuration_shows_every_option_with_its_default() -> Result<(), NodeError> {
  let example = include_str!("../../../../config/kimquy.toml");
  NodeConfig::parse(example)?;
  // Lines that start with "#" and no space are options left out.
  let every_option: String = example
    .lines()
    .map(|line| match line.strip_prefix('#') {
      Some(option) if !option.is_empty() && !option.starts_with(' ') => option,
      _ => line,
    })
    .flat_map(|line| [line, "\n"])
    .collect();
  let config = NodeConfig::parse(&every_option.replace("<catalog-id>", CATALOG))?;
  for option in OPTIONS {
    let name = option.name.replace(PLUGIN, "x-example");
    let shown = config.global.get(&name);
    assert!(shown.is_some(), "{name} is missing");
    let default = (option.default)(&config);
    let switch = option_info(&name).is_some_and(|info| info.kind == "flag");
    assert!(
      !switch || default != Value::None,
      "{name} shows neither on nor off"
    );
    if default != Value::None {
      assert_eq!(shown, Some(&default), "{name}");
    }
  }
  Ok(())
}

#[test]
fn a_page_for_guests_needs_an_address_of_its_own_on_a_node_that_shows_itself()
-> Result<(), NodeError> {
  let config =
    NodeConfig::parse("[web]\nlisten = \"127.0.0.1:1\"\n[guest]\nlisten = \"127.0.0.1:2\"\n")?;
  assert_eq!(config.guest_listen()?.map(|at| at.port()), Some(2));
  for refused in [
    "[web]\nlisten = \"127.0.0.1:1\"\n[guest]\nlisten = \"127.0.0.1:1\"\n",
    "[network]\naddress = \"relay-only\"\nrelays = [\"https://relay.example.org\"]\n[guest]\nlisten = \"127.0.0.1:2\"\n",
  ] {
    assert!(NodeConfig::parse(refused).is_err(), "{refused}");
  }
  Ok(())
}

#[test]
fn a_node_that_hides_its_address_posts_messages_through_a_proxy_alone() -> Result<(), NodeError> {
  let hidden = "[network]\naddress = \"relay-only\"\nrelays = [\"https://relay.example.org\"]\n";
  let webhook = "[alerts]\nwebhook = \"https://chat.example.org/hook\"\n";
  let proxy = "[sources.http]\nproxy = \"socks5h://127.0.0.1:9050\"\n";
  assert!(NodeConfig::parse(&format!("{hidden}{webhook}")).is_err());
  let config = NodeConfig::parse(&format!("{hidden}{webhook}{proxy}"))?;
  assert_eq!(
    config.webhook()?.as_deref(),
    Some("https://chat.example.org/hook")
  );
  assert_eq!(NodeConfig::parse(webhook)?.webhook()?, config.webhook()?);
  for wrong in [
    "chat.example.org",
    "ftp://a.example",
    "https://",
    "file:///etc/passwd",
  ] {
    let text = format!("[alerts]\nwebhook = \"{wrong}\"\n");
    assert!(NodeConfig::parse(&text).is_err(), "{wrong}");
  }
  Ok(())
}
