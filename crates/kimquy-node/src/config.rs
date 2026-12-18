//! The node's configuration file: operator options with scopes.
//!
//! Every option is declared once in [`OPTIONS`] with the scopes it may be
//! set in and its built-in default. An option set in a narrower scope wins;
//! an option set nowhere takes its default. A name that is not declared, a
//! value of the wrong type, an option in a scope it does not allow, or a
//! combination that breaks a guarantee is refused when the file loads, so
//! nothing is ignored or overridden silently (`docs/design.md`,
//! "Configuration").

use std::collections::BTreeMap;
use std::fmt;
use std::net::SocketAddr;

use kimquy_catalog::{CatalogId, License};
use kimquy_net::{AddressMode, NetConfig};
use toml::{Table, Value as Toml};

use crate::NodeError;

/// Where an option is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Scope {
  /// The whole node.
  Global,
  /// One catalog, in a `[catalog."<CatalogID>"]` table.
  Catalog(CatalogId),
}

/// Where the value in effect came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
  /// The built-in default.
  Default,
  /// The global section.
  Global,
  /// The catalog's table.
  Catalog,
}

/// An option value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
  /// Text, or one of a fixed set of words.
  Text(String),
  /// A list of text.
  List(Vec<String>),
  /// A whole number, or a size in bytes.
  Number(u64),
  /// On or off.
  Flag(bool),
  /// Unset, for an option whose default is to have no value.
  None,
}

impl fmt::Display for Value {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Value::Text(t) => write!(f, "{t:?}"),
      Value::List(items) => write!(f, "{items:?}"),
      Value::Number(n) => write!(f, "{n}"),
      Value::Flag(on) => write!(f, "{on}"),
      Value::None => write!(f, "(none)"),
    }
  }
}

#[derive(Clone, Copy)]
enum Kind {
  Word(&'static [&'static str]),
  SocketAddr,
  List,
  Count,
  Size,
  Seconds,
  Flag,
  Path,
}

/// A declared option.
pub struct OptionSpec {
  /// Its name, as written in the file. `<plugin>` stands for the name of a
  /// source plugin, which starts with `x-`.
  pub name: &'static str,
  kind: Kind,
  catalog: bool,
  default: fn() -> Value,
}

/// Every operator option this node understands.
pub const OPTIONS: &[OptionSpec] = &[
  OptionSpec {
    name: "network.address",
    kind: Kind::Word(&["public", "relay-only"]),
    catalog: false,
    default: || Value::Text("public".into()),
  },
  OptionSpec {
    name: "network.relays",
    kind: Kind::List,
    catalog: false,
    default: || Value::List(vec![]),
  },
  OptionSpec {
    name: "network.seeds",
    kind: Kind::List,
    catalog: false,
    default: || Value::List(vec![]),
  },
  OptionSpec {
    name: "network.bind",
    kind: Kind::SocketAddr,
    catalog: false,
    default: || Value::None,
  },
  OptionSpec {
    name: "network.transport",
    kind: Kind::Word(&["direct", "obfs4", "snowflake"]),
    catalog: false,
    default: || Value::Text("direct".into()),
  },
  // Bridge lines: `<transport> <ip:port> <relay URL> [key=value ...]`.
  OptionSpec {
    name: "network.bridges",
    kind: Kind::List,
    catalog: false,
    default: || Value::List(vec![]),
  },
  // The pluggable transport program, such as lyrebird for obfs4.
  OptionSpec {
    name: "network.transport_command",
    kind: Kind::Path,
    catalog: false,
    default: || Value::None,
  },
  // IP data files in the MaxMind DB format, such as DB-IP's IP to Country
  // Lite and IP to ASN Lite, to check where holders are.
  OptionSpec {
    name: "ip_data.country_file",
    kind: Kind::Path,
    catalog: false,
    default: || Value::None,
  },
  OptionSpec {
    name: "ip_data.network_file",
    kind: Kind::Path,
    catalog: false,
    default: || Value::None,
  },
  OptionSpec {
    name: "network.dht_per_range",
    kind: Kind::Count,
    catalog: false,
    default: || Value::Number(kimquy_net::DEFAULT_DHT_PER_RANGE as u64),
  },
  // Nothing is stored for others unless the operator gives space.
  OptionSpec {
    name: "storage.quota",
    kind: Kind::Size,
    catalog: true,
    default: || Value::Number(0),
  },
  // `open` stands for every SPDX license and public domain; `unknown` and
  // `LicenseRef-own-work` replicate only when listed (design rule 3).
  OptionSpec {
    name: "licenses.allow",
    kind: Kind::List,
    catalog: true,
    default: || Value::List(vec![OPEN_LICENSES.into()]),
  },
  OptionSpec {
    name: "audits.enabled",
    kind: Kind::Flag,
    catalog: true,
    default: || Value::Flag(true),
  },
  // Built-in sources are on with a public address and off in relay-only
  // mode, where they would show the node's address to third parties.
  OptionSpec {
    name: "sources.http.enabled",
    kind: Kind::Flag,
    catalog: true,
    default: || Value::None,
  },
  OptionSpec {
    name: "sources.http.fetch_for_readers",
    kind: Kind::Flag,
    catalog: true,
    default: || Value::Flag(true),
  },
  OptionSpec {
    name: "sources.http.fetch_for_healing",
    kind: Kind::Flag,
    catalog: true,
    default: || Value::Flag(true),
  },
  OptionSpec {
    name: "sources.bittorrent.enabled",
    kind: Kind::Flag,
    catalog: true,
    default: || Value::None,
  },
  OptionSpec {
    name: "sources.bittorrent.fetch_for_readers",
    kind: Kind::Flag,
    catalog: true,
    default: || Value::Flag(true),
  },
  OptionSpec {
    name: "sources.bittorrent.fetch_for_healing",
    kind: Kind::Flag,
    catalog: true,
    default: || Value::Flag(true),
  },
  OptionSpec {
    name: "sources.iroh-blobs.enabled",
    kind: Kind::Flag,
    catalog: true,
    default: || Value::None,
  },
  OptionSpec {
    name: "sources.iroh-blobs.fetch_for_readers",
    kind: Kind::Flag,
    catalog: true,
    default: || Value::Flag(true),
  },
  OptionSpec {
    name: "sources.iroh-blobs.fetch_for_healing",
    kind: Kind::Flag,
    catalog: true,
    default: || Value::Flag(true),
  },
  // A reader waits `reader_wait` seconds for a group from holders, plus the
  // time the group takes at `reader_min_rate` bytes per second, then reads
  // it from the file's sources. A rate of 0 waits for holders.
  OptionSpec {
    name: "sources.reader_wait",
    kind: Kind::Seconds,
    catalog: true,
    default: || Value::Number(5),
  },
  OptionSpec {
    name: "sources.reader_min_rate",
    kind: Kind::Size,
    catalog: true,
    default: || Value::Number(256 << 10),
  },
  // Source plugins are programs the operator names; each is off until
  // enabled, and is assumed to show the node's address until the operator
  // states otherwise.
  OptionSpec {
    name: "sources.<plugin>.command",
    kind: Kind::Path,
    catalog: false,
    default: || Value::None,
  },
  OptionSpec {
    name: "sources.<plugin>.exposes_address",
    kind: Kind::Flag,
    catalog: false,
    default: || Value::Flag(true),
  },
  OptionSpec {
    name: "sources.<plugin>.enabled",
    kind: Kind::Flag,
    catalog: true,
    default: || Value::Flag(false),
  },
  OptionSpec {
    name: "sources.<plugin>.fetch_for_readers",
    kind: Kind::Flag,
    catalog: true,
    default: || Value::Flag(true),
  },
  OptionSpec {
    name: "sources.<plugin>.fetch_for_healing",
    kind: Kind::Flag,
    catalog: true,
    default: || Value::Flag(true),
  },
  OptionSpec {
    name: "healing.enabled",
    kind: Kind::Flag,
    catalog: true,
    default: || Value::Flag(true),
  },
  // Bytes per second each catalog's replication may fetch; 0 for no limit.
  OptionSpec {
    name: "healing.bandwidth",
    kind: Kind::Size,
    catalog: true,
    default: || Value::Number(0),
  },
];

/// The placeholder for a plugin's name in [`OptionSpec::name`].
const PLUGIN: &str = "<plugin>";

/// Why an external source is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourcePurpose {
  /// For a reader of a file.
  Reading,
  /// To rebuild a group below its healing threshold.
  Healing,
}

/// A source plugin from `sources.<plugin>.command`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plugin {
  /// Its name, such as `x-example`.
  pub name: String,
  /// Its program.
  pub command: std::path::PathBuf,
  /// Whether its program shows the node's address to a third party.
  pub exposes_address: bool,
}

/// A pluggable transport from `network.transport`.
#[derive(Debug, Clone)]
pub struct Transport {
  /// The transport, such as `obfs4`.
  pub name: String,
  /// Its program.
  pub command: std::path::PathBuf,
  /// The bridges it reaches relays through.
  pub bridges: Vec<kimquy_wire::Bridge>,
}

/// Built-in sources that show the node's address.
const EXPOSING_SOURCES: [&str; 3] = ["http", "iroh-blobs", "bittorrent"];

/// The `licenses.allow` entry for every SPDX license and public domain.
const OPEN_LICENSES: &str = "open";

fn spec(name: &str) -> Option<&'static OptionSpec> {
  OPTIONS.iter().find(|o| match o.name.split_once(PLUGIN) {
    Some((prefix, suffix)) => name
      .strip_prefix(prefix)
      .and_then(|rest| rest.strip_suffix(suffix))
      .is_some_and(is_plugin_name),
    None => o.name == name,
  })
}

/// Whether `name` names a source plugin: `x-` and lowercase letters, digits
/// and hyphens.
fn is_plugin_name(name: &str) -> bool {
  name.strip_prefix("x-").is_some_and(|rest| {
    !rest.is_empty()
      && rest
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
  })
}

/// The plugin a `sources.<plugin>.<option>` name belongs to.
fn plugin_of(name: &str) -> Option<&str> {
  let plugin = name.strip_prefix("sources.")?.split('.').next()?;
  is_plugin_name(plugin).then_some(plugin)
}

/// A loaded configuration file.
#[derive(Debug, Clone, Default)]
pub struct NodeConfig {
  global: BTreeMap<String, Value>,
  catalogs: BTreeMap<CatalogId, BTreeMap<String, Value>>,
}

impl NodeConfig {
  /// Reads and checks a configuration file's text.
  pub fn parse(text: &str) -> Result<Self, NodeError> {
    let table: Table = text.parse().map_err(|e| config_error(format!("{e}")))?;
    let mut config = Self::default();
    for (section, value) in table {
      if section == "catalog" {
        let Toml::Table(catalogs) = value else {
          return Err(config_error(
            "[catalog] holds one table per CatalogID".into(),
          ));
        };
        for (id, options) in catalogs {
          let catalog: CatalogId = id.parse()?;
          let Toml::Table(options) = options else {
            return Err(config_error(format!("catalog.\"{id}\" must be a table")));
          };
          let mut values = BTreeMap::new();
          read_options(&mut values, "", options, true)?;
          config.catalogs.insert(catalog, values);
        }
      } else {
        let mut one = Table::new();
        one.insert(section, value);
        read_options(&mut config.global, "", one, false)?;
      }
    }
    config.net_config([0; 32])?.validate()?;
    config.check_plugins()?;
    config.check_sources()?;
    config.transport()?;
    Ok(config)
  }

  /// The value in effect for `name` in `scope`, and where it came from.
  pub fn get(&self, name: &str, scope: Scope) -> Result<(Value, Origin), NodeError> {
    let spec = spec(name).ok_or_else(|| config_error(format!("unknown option {name}")))?;
    if let Scope::Catalog(id) = scope
      && let Some(value) = self.catalogs.get(&id).and_then(|c| c.get(name))
    {
      return Ok((value.clone(), Origin::Catalog));
    }
    match self.global.get(name) {
      Some(value) => Ok((value.clone(), Origin::Global)),
      None => Ok(((spec.default)(), Origin::Default)),
    }
  }

  fn number(&self, name: &str, scope: Scope) -> Result<u64, NodeError> {
    match self.get(name, scope)?.0 {
      Value::Number(n) => Ok(n),
      other => Err(config_error(format!(
        "{name} is {other}, expected a number"
      ))),
    }
  }

  fn list(&self, name: &str) -> Result<Vec<String>, NodeError> {
    self.list_in(name, Scope::Global)
  }

  fn list_in(&self, name: &str, scope: Scope) -> Result<Vec<String>, NodeError> {
    match self.get(name, scope)?.0 {
      Value::List(items) => Ok(items),
      other => Err(config_error(format!("{name} is {other}, expected a list"))),
    }
  }

  /// `storage.quota` for `catalog`: bytes the node gives it; 0 keeps the
  /// catalog searchable and readable without holding its content.
  pub fn quota(&self, catalog: CatalogId) -> Result<u64, NodeError> {
    self.number("storage.quota", Scope::Catalog(catalog))
  }

  /// Whether the on-off option `name` is on for `catalog`.
  pub fn enabled(&self, name: &str, catalog: CatalogId) -> Result<bool, NodeError> {
    match self.get(name, Scope::Catalog(catalog))?.0 {
      Value::Flag(on) => Ok(on),
      other => Err(config_error(format!(
        "{name} is {other}, expected true or false"
      ))),
    }
  }

  /// The pluggable transport the node's relay connections go through, with
  /// its program and bridges; `None` for direct connections. Refuses a
  /// transport without bridges or program, on a node that is not
  /// relay-only, or with a relay no bridge leads to.
  pub fn transport(&self) -> Result<Option<Transport>, NodeError> {
    let name = match self.get("network.transport", Scope::Global)?.0 {
      Value::Text(name) if name != "direct" => name,
      _ => return Ok(None),
    };
    let command = match self.get("network.transport_command", Scope::Global)?.0 {
      Value::Text(path) => std::path::PathBuf::from(path),
      _ => {
        return Err(config_error(format!(
          "network.transport = \"{name}\" needs network.transport_command, the transport's program"
        )));
      }
    };
    if !self.relay_only()? {
      return Err(config_error(format!(
        "network.transport = \"{name}\" needs network.address = \"relay-only\", so no direct path bypasses the transport"
      )));
    }
    let bridges = self
      .list("network.bridges")?
      .iter()
      .map(|line| line.parse::<kimquy_wire::Bridge>())
      .collect::<Result<Vec<_>, _>>()
      .map_err(|e| config_error(format!("network.bridges: {e}")))?;
    if bridges.is_empty() {
      return Err(config_error(format!(
        "network.transport = \"{name}\" needs at least one entry in network.bridges"
      )));
    }
    for relay in self.list("network.relays")? {
      let bridged = kimquy_wire::bridge::relay_endpoint(&relay)
        .is_ok_and(|(host, port)| bridges.iter().any(|b| b.leads_to(&host, port)));
      if !bridged {
        return Err(config_error(format!(
          "network.relays: no bridge in network.bridges leads to {relay}"
        )));
      }
    }
    Ok(Some(Transport {
      name,
      command,
      bridges,
    }))
  }

  /// The IP data files from `ip_data.country_file` and `ip_data.network_file`, opened.
  pub fn ip_data(&self) -> Result<crate::locate::IpData, NodeError> {
    let path = |name: &str| -> Result<Option<std::path::PathBuf>, NodeError> {
      Ok(match self.get(name, Scope::Global)?.0 {
        Value::Text(path) => Some(path.into()),
        _ => None,
      })
    };
    crate::locate::IpData::open(
      path("ip_data.country_file")?.as_deref(),
      path("ip_data.network_file")?.as_deref(),
    )
  }

  fn relay_only(&self) -> Result<bool, NodeError> {
    Ok(matches!(self.get("network.address", Scope::Global)?.0, Value::Text(w) if w == "relay-only"))
  }

  /// The source plugins the operator named, with their programs.
  pub fn plugins(&self) -> Result<Vec<Plugin>, NodeError> {
    let mut plugins = Vec::new();
    for (name, value) in &self.global {
      let (Some(plugin), Value::Text(command)) = (plugin_of(name), value) else {
        continue;
      };
      if name != &format!("sources.{plugin}.command") {
        continue;
      }
      let exposes_address = match self
        .get(&format!("sources.{plugin}.exposes_address"), Scope::Global)?
        .0
      {
        Value::Flag(on) => on,
        _ => true,
      };
      plugins.push(Plugin {
        name: plugin.into(),
        command: command.into(),
        exposes_address,
      });
    }
    Ok(plugins)
  }

  /// Refuses options of a plugin that has no program.
  fn check_plugins(&self) -> Result<(), NodeError> {
    let named = self.plugins()?;
    let scopes = std::iter::once(&self.global).chain(self.catalogs.values());
    for name in scopes.flat_map(|values| values.keys()) {
      if let Some(plugin) = plugin_of(name)
        && !named.iter().any(|p| p.name == plugin)
      {
        return Err(config_error(format!(
          "{name} needs sources.{plugin}.command, the plugin's program"
        )));
      }
    }
    Ok(())
  }

  /// Refuses a source that shows the node's address when the node runs relay-only.
  fn check_sources(&self) -> Result<(), NodeError> {
    if !self.relay_only()? {
      return Ok(());
    }
    let plugins = self.plugins()?;
    let exposes = |source: &str| {
      EXPOSING_SOURCES.contains(&source)
        || plugins
          .iter()
          .any(|p| p.name == source && p.exposes_address)
    };
    let scopes = std::iter::once(&self.global).chain(self.catalogs.values());
    for (name, value) in scopes.flatten() {
      let source = name
        .strip_prefix("sources.")
        .and_then(|rest| rest.strip_suffix(".enabled"));
      if let Some(source) = source
        && value == &Value::Flag(true)
        && exposes(source)
      {
        return Err(config_error(format!(
          "{name} = true shows the node's address to third parties, which network.address = \"relay-only\" forbids"
        )));
      }
    }
    Ok(())
  }

  /// Whether the external source `name` may be used for `catalog`:
  /// `sources.<name>.enabled`, or by default whether the node has a public
  /// address.
  pub fn source_enabled(&self, name: &str, catalog: CatalogId) -> Result<bool, NodeError> {
    match self
      .get(&format!("sources.{name}.enabled"), Scope::Catalog(catalog))?
      .0
    {
      Value::Flag(on) => Ok(on),
      _ => Ok(!self.relay_only()?),
    }
  }

  /// Whether the external source `name` may be used for `catalog` and
  /// `purpose`: it is enabled, and `sources.<name>.fetch_for_readers` or
  /// `.fetch_for_healing` is on.
  pub fn source_used(
    &self,
    name: &str,
    catalog: CatalogId,
    purpose: SourcePurpose,
  ) -> Result<bool, NodeError> {
    let flag = match purpose {
      SourcePurpose::Reading => "fetch_for_readers",
      SourcePurpose::Healing => "fetch_for_healing",
    };
    Ok(
      self.source_enabled(name, catalog)?
        && self.enabled(&format!("sources.{name}.{flag}"), catalog)?,
    )
  }

  /// How long a reader of `catalog` waits for `bytes` from holders before
  /// it reads them from sources: `sources.reader_wait` plus the time the
  /// bytes take at `sources.reader_min_rate`. `None` with a rate of 0.
  pub fn reader_patience(
    &self,
    catalog: CatalogId,
    bytes: u64,
  ) -> Result<Option<std::time::Duration>, NodeError> {
    let scope = Scope::Catalog(catalog);
    let rate = self.number("sources.reader_min_rate", scope)?;
    if rate == 0 {
      return Ok(None);
    }
    let wait = self.number("sources.reader_wait", scope)?;
    Ok(Some(
      std::time::Duration::from_secs(wait)
        + std::time::Duration::from_secs_f64(bytes as f64 / rate as f64),
    ))
  }

  /// `healing.bandwidth` for `catalog`: bytes per second its replication
  /// may fetch, or 0 for no limit.
  pub fn healing_bandwidth(&self, catalog: CatalogId) -> Result<u64, NodeError> {
    self.number("healing.bandwidth", Scope::Catalog(catalog))
  }

  /// Whether the node replicates content of `catalog` under `license`
  /// (`licenses.allow`).
  pub fn allows(&self, catalog: CatalogId, license: &License) -> Result<bool, NodeError> {
    let allowed = self.list_in("licenses.allow", Scope::Catalog(catalog))?;
    Ok(allowed.iter().any(|entry| {
      entry == license.id() || (entry == OPEN_LICENSES && license.auto_replicates_by_default())
    }))
  }

  /// Catalogs the node subscribes to: each `[catalog."<CatalogID>"]` table.
  pub fn subscriptions(&self) -> Vec<CatalogId> {
    self.catalogs.keys().copied().collect()
  }

  /// Every option with the value in effect in `scope` and where it came from,
  /// as `kimquy config show` prints them.
  /// Options of a plugin are shown for each plugin the operator named.
  pub fn show(&self, scope: Scope) -> Result<Vec<(String, Value, Origin)>, NodeError> {
    let plugins = self.plugins()?;
    let mut shown = Vec::new();
    for option in OPTIONS
      .iter()
      .filter(|o| o.catalog || scope == Scope::Global)
    {
      let names = if option.name.contains(PLUGIN) {
        plugins
          .iter()
          .map(|p| option.name.replace(PLUGIN, &p.name))
          .collect()
      } else {
        vec![option.name.to_string()]
      };
      for name in names {
        let (value, origin) = self.get(&name, scope)?;
        shown.push((name, value, origin));
      }
    }
    Ok(shown)
  }

  /// The network options for a node with `secret_key`.
  pub fn net_config(&self, secret_key: [u8; 32]) -> Result<NetConfig, NodeError> {
    let address = match self.get("network.address", Scope::Global)?.0 {
      Value::Text(word) if word == "relay-only" => AddressMode::RelayOnly,
      _ => AddressMode::Public,
    };
    let bind = match self.get("network.bind", Scope::Global)?.0 {
      Value::Text(addr) => Some(
        addr
          .parse::<SocketAddr>()
          .map_err(|e| config_error(format!("network.bind: {e}")))?,
      ),
      _ => None,
    };
    Ok(NetConfig {
      secret_key,
      address,
      relays: self.list("network.relays")?,
      bind,
      pow_nonce: None,
      dht_per_range: usize::try_from(self.number("network.dht_per_range", Scope::Global)?)
        .map_err(|_| config_error("network.dht_per_range is too large".into()))?,
      seeds: self.list("network.seeds")?,
      proxy: None,
    })
  }
}

/// Reads the options of `table`, whose keys may be nested (`[storage] quota`
/// or `storage.quota`), into `values`.
fn read_options(
  values: &mut BTreeMap<String, Value>,
  prefix: &str,
  table: Table,
  in_catalog: bool,
) -> Result<(), NodeError> {
  for (key, value) in table {
    let name = if prefix.is_empty() {
      key
    } else {
      format!("{prefix}.{key}")
    };
    if let Toml::Table(inner) = value {
      read_options(values, &name, inner, in_catalog)?;
      continue;
    }
    let spec = spec(&name).ok_or_else(|| config_error(format!("unknown option {name}")))?;
    if in_catalog && !spec.catalog {
      return Err(config_error(format!(
        "{name} is set for the whole node, not per catalog"
      )));
    }
    let value = read_value(&name, spec.kind, value)?;
    values.insert(name, value);
  }
  Ok(())
}

fn read_value(name: &str, kind: Kind, value: Toml) -> Result<Value, NodeError> {
  let wrong = |expected: &str| config_error(format!("{name} must be {expected}"));
  Ok(match (kind, value) {
    (Kind::Word(words), Toml::String(word)) if words.contains(&word.as_str()) => Value::Text(word),
    (Kind::Word(words), _) => return Err(wrong(&format!("one of {words:?}"))),
    (Kind::SocketAddr, Toml::String(addr)) if addr.parse::<SocketAddr>().is_ok() => {
      Value::Text(addr)
    }
    (Kind::SocketAddr, _) => return Err(wrong("an address and port, such as \"0.0.0.0:4433\"")),
    (Kind::List, Toml::Array(items)) => Value::List(
      items
        .into_iter()
        .map(|item| match item {
          Toml::String(text) => Ok(text),
          _ => Err(wrong("a list of text")),
        })
        .collect::<Result<_, _>>()?,
    ),
    (Kind::List, _) => return Err(wrong("a list of text")),
    (Kind::Count, Toml::Integer(n)) if n >= 1 => Value::Number(n as u64),
    (Kind::Count, _) => return Err(wrong("a whole number of at least 1")),
    (Kind::Size, Toml::Integer(n)) if n >= 0 => Value::Number(n as u64),
    (Kind::Size, Toml::String(text)) => {
      Value::Number(parse_size(&text).ok_or_else(|| wrong("a size, such as \"500 GiB\""))?)
    }
    (Kind::Size, _) => return Err(wrong("a size, such as \"500 GiB\"")),
    (Kind::Seconds, Toml::Integer(n)) if n >= 0 => Value::Number(n as u64),
    (Kind::Seconds, _) => return Err(wrong("a whole number of seconds")),
    (Kind::Path, Toml::String(path)) if !path.trim().is_empty() => Value::Text(path),
    (Kind::Path, _) => return Err(wrong("a file path")),
    (Kind::Flag, Toml::Boolean(on)) => Value::Flag(on),
    (Kind::Flag, _) => return Err(wrong("true or false")),
  })
}

/// Reads a size such as `500 GiB`, `2 TB` or `1048576`.
pub fn parse_size(text: &str) -> Option<u64> {
  let text = text.trim();
  let split = text
    .find(|c: char| !c.is_ascii_digit())
    .unwrap_or(text.len());
  let number: u64 = text[..split].parse().ok()?;
  let unit: u64 = match text[split..].trim() {
    "" | "B" => 1,
    "KB" => 1000,
    "MB" => 1000_u64.pow(2),
    "GB" => 1000_u64.pow(3),
    "TB" => 1000_u64.pow(4),
    "KiB" => 1 << 10,
    "MiB" => 1 << 20,
    "GiB" => 1 << 30,
    "TiB" => 1 << 40,
    _ => return None,
  };
  number.checked_mul(unit)
}

fn config_error(message: String) -> NodeError {
  NodeError::Config(message)
}

#[cfg(test)]
mod tests {
  use super::*;

  const CATALOG: &str = "1111111111111111111111111111111111111111111111111111111111111111";

  #[test]
  fn relay_only_nodes_use_no_source_that_shows_their_address() -> Result<(), NodeError> {
    let catalog: CatalogId = CATALOG.parse()?;
    let relay_only =
      "[network]\naddress = \"relay-only\"\nrelays = [\"https://relay.example.org\"]\n";
    assert!(!NodeConfig::parse(relay_only)?.source_enabled("http", catalog)?);
    assert!(NodeConfig::parse("")?.source_enabled("http", catalog)?);
    let refused = NodeConfig::parse(&format!(
      "{relay_only}\n[catalog.\"{CATALOG}\"]\nsources.http.enabled = true\n"
    ));
    assert!(refused.is_err());
    Ok(())
  }

  #[test]
  fn a_plugin_is_off_until_enabled_and_needs_a_program() -> Result<(), NodeError> {
    let catalog: CatalogId = CATALOG.parse()?;
    let command = "[sources.x-archive]\ncommand = \"/usr/local/bin/kimquy-source-archive\"\n";
    let config = NodeConfig::parse(command)?;
    assert_eq!(config.plugins()?.len(), 1);
    assert!(!config.source_enabled("x-archive", catalog)?);
    let enabled = format!("{command}\n[catalog.\"{CATALOG}\"]\nsources.x-archive.enabled = true\n");
    assert!(NodeConfig::parse(&enabled)?.source_enabled("x-archive", catalog)?);

    let relay_only =
      "[network]\naddress = \"relay-only\"\nrelays = [\"https://relay.example.org\"]\n";
    assert!(NodeConfig::parse(&format!("{relay_only}{enabled}")).is_err());
    let hidden = format!(
      "{relay_only}{command}exposes_address = false\n\n[catalog.\"{CATALOG}\"]\nsources.x-archive.enabled = true\n"
    );
    assert!(NodeConfig::parse(&hidden)?.source_enabled("x-archive", catalog)?);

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
  fn a_transport_needs_relay_only_a_program_and_a_bridge_for_every_relay() -> Result<(), NodeError>
  {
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
      "[network]\naddress = \"relay-only\"\n".to_string(),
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
}
