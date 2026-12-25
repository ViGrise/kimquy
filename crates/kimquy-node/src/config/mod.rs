//! The node's configuration file: operator options with scopes.
//!
//! Every option is declared once in [`OPTIONS`] with the scopes it may be
//! set in and its built-in default. An option set in a narrower scope wins;
//! an option set nowhere takes its default. A name that is not declared, a
//! value of the wrong type, an option in a scope it does not allow, or a
//! combination that breaks a guarantee is refused when the file loads, so
//! nothing is ignored or overridden silently (`docs/configuration.md`,
//! "Validation").

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::net::SocketAddr;
use std::path::Path;

use kimquy_bittorrent::BitTorrentOptions;
use kimquy_catalog::{CatalogId, License};
use kimquy_content::ContentId;
use kimquy_net::{AddressMode, NetConfig, ServeLimits};
use toml::{Table, Value as Toml};

use crate::NodeError;
use crate::folder::settings::expand_home;
use crate::folder::{PublishFolder, read_folders};

mod about;
mod edit;
mod options;
mod parse;
#[cfg(test)]
mod tests;

pub use about::{OptionInfo, option_info};
pub use edit::ConfigEdit;
pub use options::{Applies, OPTIONS, OptionSpec};
pub use parse::{BLOCK_SIZES, parse_block_size, parse_size};

use options::{PLUGIN, plugin_of, spec};
use parse::{TableKind, config_error, read_options};

/// Where an option is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Scope {
  /// The whole node.
  Global,
  /// One catalog, in a `[catalog."<CatalogID>"]` table.
  Catalog(CatalogId),
  /// One file, in a `[file."<ContentID>"]` table, listed by a catalog
  /// whose table applies where the file's leaves an option unset.
  File(Option<CatalogId>, ContentId),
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
  /// The file's table.
  File,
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

/// Why an external source is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourcePurpose {
  /// For a reader of a file.
  Reading,
  /// To rebuild a group below its healing threshold.
  Healing,
}

/// The files of the IP data, any of which may be absent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct IpDataFiles {
  pub(crate) country: Option<std::path::PathBuf>,
  pub(crate) network: Option<std::path::PathBuf>,
  pub(crate) city: Option<std::path::PathBuf>,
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

/// The files of a catalog that guests may download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestDownloads {
  /// None: guests only look.
  None,
  /// Those the node keeps whole.
  Whole,
  /// Also those the node reads from holders and sources as a guest asks.
  All,
}

/// The `licenses.allow` entry for every SPDX license and public domain.
pub(super) const OPEN_LICENSES: &str = "open";

/// Whether a table of `old` or `new` sets `name` to another value than the
/// same table of the other.
fn differs_in_tables<K: Ord>(
  old: &BTreeMap<K, BTreeMap<String, Value>>,
  new: &BTreeMap<K, BTreeMap<String, Value>>,
  name: &str,
) -> bool {
  old
    .keys()
    .chain(new.keys())
    .any(|key| old.get(key).and_then(|t| t.get(name)) != new.get(key).and_then(|t| t.get(name)))
}

/// Most groups a catalog's replication works on side by side.
const MOST_TRANSFERS: u64 = 256;

/// Folder of the log files under the store folder.
const LOG_FOLDER: &str = "logs";

/// A loaded configuration file.
#[derive(Debug, Clone, Default)]
pub struct NodeConfig {
  /// The file it was read from.
  file: Option<std::path::PathBuf>,
  global: BTreeMap<String, Value>,
  /// The program and arguments that read PDF files for the search index.
  pdf_reader: Option<(std::path::PathBuf, Vec<String>)>,
  catalogs: BTreeMap<CatalogId, BTreeMap<String, Value>>,
  files: BTreeMap<ContentId, BTreeMap<String, Value>>,
  folders: Vec<PublishFolder>,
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
          read_options(&mut values, "", options, TableKind::Catalog)?;
          config.catalogs.insert(catalog, values);
        }
      } else if section == "file" {
        let Toml::Table(files) = value else {
          return Err(config_error("[file] holds one table per ContentID".into()));
        };
        for (id, options) in files {
          let content: ContentId = id
            .parse()
            .map_err(|_| config_error(format!("file.\"{id}\" is not a ContentID")))?;
          let Toml::Table(options) = options else {
            return Err(config_error(format!("file.\"{id}\" must be a table")));
          };
          let mut values = BTreeMap::new();
          read_options(&mut values, "", options, TableKind::File)?;
          config.files.insert(content, values);
        }
      } else if section == "folder" {
        config.folders = read_folders(value)?;
      } else {
        let mut one = Table::new();
        one.insert(section, value);
        read_options(&mut config.global, "", one, TableKind::Global)?;
      }
    }
    if config.relay_only()? && config.list("network.relays")?.is_empty() {
      return Err(config_error(
        "network.address = \"relay-only\" reaches other nodes only through relays, and network.relays names none (its default, the relays of the public network, applies only while network.public_network is on): name a relay in network.relays, or set network.address = \"public\"".into(),
      ));
    }
    config.net_config([0; 32])?.validate()?;
    config.check_plugins()?;
    config.blocklist_local()?;
    config.blocklist_feeds()?;
    config.trusted_nodes()?;
    config.check_sources()?;
    config.check_source_order()?;
    config.check_guests()?;
    config.file_folders()?;
    config.transport()?;
    config.bittorrent(std::path::Path::new(""))?;
    Ok(config)
  }

  /// The value in effect for `name` in `scope`, and where it came from.
  pub fn get(&self, name: &str, scope: Scope) -> Result<(Value, Origin), NodeError> {
    let spec = spec(name).ok_or_else(|| config_error(format!("unknown option {name}")))?;
    if let Scope::File(_, content) = scope
      && let Some(value) = self.files.get(&content).and_then(|f| f.get(name))
    {
      return Ok((value.clone(), Origin::File));
    }
    let catalog = match scope {
      Scope::Catalog(id) | Scope::File(Some(id), _) => Some(id),
      _ => None,
    };
    if let Some(id) = catalog
      && let Some(value) = self.catalogs.get(&id).and_then(|c| c.get(name))
    {
      return Ok((value.clone(), Origin::Catalog));
    }
    match self.global.get(name) {
      Some(value) => Ok((value.clone(), Origin::Global)),
      None => Ok(((spec.default)(self), Origin::Default)),
    }
  }

  /// The value `name` takes when no table of this file sets it.
  pub fn default_of(&self, name: &str) -> Option<Value> {
    spec(name).map(|spec| (spec.default)(self))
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

  /// `cache.mount_size`: bytes of disk for the groups mounts have read.
  pub fn mount_cache(&self) -> Result<u64, NodeError> {
    self.number("cache.mount_size", Scope::Global)
  }

  /// `web.listen` and `web.files`: where to serve the web interface, and the
  /// folder with its files, when one is named. `None` serves nothing.
  pub fn web(&self) -> Result<Option<(SocketAddr, Option<std::path::PathBuf>)>, NodeError> {
    let Value::Text(listen) = self.get("web.listen", Scope::Global)?.0 else {
      return Ok(None);
    };
    let listen = listen
      .parse()
      .map_err(|e| config_error(format!("web.listen: {e}")))?;
    Ok(Some((listen, self.web_files()?)))
  }

  /// `web.files`: the folder with the files of the web interface, which the
  /// page for guests uses too.
  pub fn web_files(&self) -> Result<Option<std::path::PathBuf>, NodeError> {
    Ok(match self.get("web.files", Scope::Global)?.0 {
      Value::Text(folder) => Some(folder.into()),
      _ => None,
    })
  }

  /// `web.terminal`: whether the web interface opens a shell of this machine.
  pub fn web_terminal(&self) -> Result<bool, NodeError> {
    Ok(self.get("web.terminal", Scope::Global)?.0 == Value::Flag(true))
  }

  /// `log.level`, `log.folder` and `log.keep`: the least important events the
  /// program that runs the node on `store` writes, the folder of the daily
  /// files, and how many of them stay, which is none without `log.files`.
  pub fn log(&self, store: &Path) -> Result<(String, std::path::PathBuf, usize), NodeError> {
    let Value::Text(level) = self.get("log.level", Scope::Global)?.0 else {
      return Err(config_error("log.level is not a word".into()));
    };
    let folder = match self.get("log.folder", Scope::Global)?.0 {
      Value::Text(folder) => expand_home(&folder)?,
      _ => store.join(LOG_FOLDER),
    };
    let keep = match self.get("log.files", Scope::Global)?.0 {
      Value::Flag(false) => 0,
      _ => usize::try_from(self.number("log.keep", Scope::Global)?).unwrap_or(usize::MAX),
    };
    Ok((level, folder, keep))
  }

  /// Logs the options that decide what a node does and how others reach it.
  pub(crate) fn log_settings(&self) -> Result<(), NodeError> {
    let word = |name: &str| -> Result<String, NodeError> {
      Ok(match self.get(name, Scope::Global)?.0 {
        Value::Text(text) => text,
        value => value.to_string(),
      })
    };
    tracing::info!(
      address = word("network.address")?,
      bind = word("network.bind")?,
      public_network = word("network.public_network")?,
      relays = self.list("network.relays")?.len(),
      transport = word("network.transport")?,
      followed_catalogs = self.subscriptions().len(),
      publish_folders = self.folders().len(),
      web = word("web.listen")?,
      guests = word("guest.listen")?,
      bittorrent = word("sources.bittorrent.enabled")?,
      "Node settings"
    );
    Ok(())
  }

  /// `guest.listen`: where to serve the page for guests.
  pub fn guest_listen(&self) -> Result<Option<SocketAddr>, NodeError> {
    let Value::Text(listen) = self.get("guest.listen", Scope::Global)?.0 else {
      return Ok(None);
    };
    let listen = listen
      .parse()
      .map_err(|e| config_error(format!("guest.listen: {e}")))?;
    Ok(Some(listen))
  }

  /// `guest.downloads`: the files of `catalog` guests may download.
  pub fn guest_downloads(&self, catalog: CatalogId) -> Result<GuestDownloads, NodeError> {
    let word = self.get("guest.downloads", Scope::Catalog(catalog))?.0;
    Ok(match word {
      Value::Text(word) if word == "all" => GuestDownloads::All,
      Value::Text(word) if word == "whole" => GuestDownloads::Whole,
      _ => GuestDownloads::None,
    })
  }

  /// Whether guests see what the option `name` shows of the node itself.
  pub(crate) fn shows_guests(&self, name: &str) -> Result<bool, NodeError> {
    self.flag(name, Scope::Global)
  }

  /// `guest.total_rate` and `guest.download_rate`: bytes per second of all
  /// downloads of guests together, and of each one; 0 for no limit.
  pub fn guest_rates(&self) -> Result<(u64, u64), NodeError> {
    Ok((
      self.number("guest.total_rate", Scope::Global)?,
      self.number("guest.download_rate", Scope::Global)?,
    ))
  }

  /// `guest.downloads_at_once`: downloads of guests that run side by side.
  pub fn guest_downloads_at_once(&self) -> Result<u64, NodeError> {
    self.number("guest.downloads_at_once", Scope::Global)
  }

  /// `releases.check`: whether the node looks for newer releases.
  pub fn checks_releases(&self) -> Result<bool, NodeError> {
    self.flag("releases.check", Scope::Global)
  }

  /// `alerts.webhook`: where messages for the operator are posted, if
  /// anywhere.
  pub fn webhook(&self) -> Result<Option<String>, NodeError> {
    Ok(match self.get("alerts.webhook", Scope::Global)?.0 {
      Value::Text(url) => Some(url),
      _ => None,
    })
  }

  /// Refuses a page for guests that would undo what other options promise.
  fn check_guests(&self) -> Result<(), NodeError> {
    let Some(listen) = self.guest_listen()? else {
      return Ok(());
    };
    if self.relay_only()? {
      return Err(config_error(
        "guest.listen shows this node to anyone who opens its page, which network.address = \"relay-only\" forbids".into(),
      ));
    }
    if self.web()?.is_some_and(|(web, _)| web == listen) {
      return Err(config_error(
        "guest.listen and web.listen name the same address: guests need one of their own".into(),
      ));
    }
    Ok(())
  }

  /// `compute.threads`: threads that encode files and compute placement.
  pub fn compute_threads(&self) -> Result<usize, NodeError> {
    let threads = self.number("compute.threads", Scope::Global)?;
    Ok(match usize::try_from(threads).unwrap_or(usize::MAX) {
      0 => crate::parallel::default_threads(),
      threads => threads,
    })
  }

  /// `cache.read_ahead`: bytes of the groups a read fetches side by side.
  pub fn read_ahead(&self) -> Result<u64, NodeError> {
    self.number("cache.read_ahead", Scope::Global)
  }

  /// `sharing.cache`: bytes of disk for shards of files the node read.
  pub fn shared_reads(&self) -> Result<u64, NodeError> {
    self.number("sharing.cache", Scope::Global)
  }

  /// How long a file read through BitTorrent is seeded: until the node gave
  /// back `bittorrent.seed_ratio` percent of what it took, for at most
  /// `bittorrent.seed_time` seconds.
  pub fn gives_back(&self, catalog: CatalogId) -> Result<(u64, u64), NodeError> {
    let scope = Scope::Catalog(catalog);
    Ok((
      self.number("bittorrent.seed_ratio", scope)?,
      self.number("bittorrent.seed_time", scope)?,
    ))
  }

  /// Whether the on-off option `name` is on for `catalog`.
  pub fn enabled(&self, name: &str, catalog: CatalogId) -> Result<bool, NodeError> {
    self.flag(name, Scope::Catalog(catalog))
  }

  fn flag(&self, name: &str, scope: Scope) -> Result<bool, NodeError> {
    match self.get(name, scope)?.0 {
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

  /// `ip_data.download`: whether the node keeps the DB-IP Lite files in its
  /// store folder while the operator names no IP data files.
  pub fn ip_data_download(&self) -> Result<bool, NodeError> {
    self.flag("ip_data.download", Scope::Global)
  }

  /// `ip_data.city`: whether the map shows the cities of IP addresses, from
  /// `ip_data.city_file` or the DB-IP Lite file that the node downloads.
  pub fn ip_data_city(&self) -> Result<bool, NodeError> {
    self.flag("ip_data.city", Scope::Global)
  }

  /// `ip_data.country_file`, `ip_data.network_file` and, while
  /// `ip_data.city` is on, `ip_data.city_file`.
  pub(crate) fn ip_data_files(&self) -> Result<IpDataFiles, NodeError> {
    let path = |name: &str| -> Result<Option<std::path::PathBuf>, NodeError> {
      Ok(match self.get(name, Scope::Global)?.0 {
        Value::Text(path) => Some(path.into()),
        _ => None,
      })
    };
    Ok(IpDataFiles {
      country: path("ip_data.country_file")?,
      network: path("ip_data.network_file")?,
      city: if self.ip_data_city()? {
        path("ip_data.city_file")?
      } else {
        None
      },
    })
  }

  /// Whether the node seeds the torrents of whole files in `scope`.
  pub fn seeds(&self, scope: Scope) -> Result<bool, NodeError> {
    self.flag("bittorrent.seed", scope)
  }

  /// The BitTorrent client's options for the store folder `folder`: it
  /// accepts peers when any catalog seeds or reads from swarms.
  pub fn bittorrent(&self, folder: &std::path::Path) -> Result<BitTorrentOptions, NodeError> {
    let seeding = self.tables().any(|values| {
      ["bittorrent.seed", "sources.bittorrent.enabled"]
        .iter()
        .any(|name| values.get(*name) == Some(&Value::Flag(true)))
    });
    let bind = match self.get("bittorrent.bind", Scope::Global)?.0 {
      Value::Text(addr) => addr
        .parse::<SocketAddr>()
        .map_err(|e| config_error(format!("bittorrent.bind: {e}")))?,
      _ => SocketAddr::from(([0, 0, 0, 0], 0)),
    };
    Ok(BitTorrentOptions {
      folder: folder.to_path_buf(),
      dht: true,
      peers: self
        .list("bittorrent.peers")?
        .iter()
        .map(|peer| {
          peer
            .parse()
            .map_err(|e| config_error(format!("bittorrent.peers: {peer}: {e}")))
        })
        .collect::<Result<_, _>>()?,
      listen: seeding.then_some(bind),
      upload_rate: self.number("bittorrent.upload_rate", Scope::Global)?,
      download_rate: self.number("bittorrent.download_rate", Scope::Global)?,
    })
  }

  /// The global section and every catalog and file table.
  fn tables(&self) -> impl Iterator<Item = &BTreeMap<String, Value>> {
    std::iter::once(&self.global)
      .chain(self.catalogs.values())
      .chain(self.files.values())
  }

  /// Has the node index the text of PDF files, where
  /// `search.index_content` is on, by running `program` with `args`, the
  /// file and a path: see [`kimquy_search::PdfReader`].
  pub fn with_pdf_reader(mut self, program: std::path::PathBuf, args: Vec<String>) -> Self {
    self.pdf_reader = Some((program, args));
    self
  }

  /// The PDF reader, with its texts in `scratch` while they are read.
  pub(crate) fn pdf_reader(&self, scratch: std::path::PathBuf) -> Option<kimquy_search::PdfReader> {
    let (program, args) = self.pdf_reader.clone()?;
    Some(kimquy_search::PdfReader {
      program,
      args,
      scratch,
    })
  }

  /// The publish folders, from the `[[folder]]` tables.
  pub fn folders(&self) -> &[PublishFolder] {
    &self.folders
  }

  /// The file this configuration was read from.
  pub fn file(&self) -> Option<&std::path::Path> {
    self.file.as_deref()
  }

  /// `files.folders`: the folders besides the publish folders whose files the
  /// interface shows and changes.
  pub fn file_folders(&self) -> Result<Vec<std::path::PathBuf>, NodeError> {
    let folders = self.list("files.folders")?;
    let full = |path: &String| {
      expand_home(path).map_err(|_| config_error(format!("files.folders: {path} is no full path")))
    };
    folders.iter().map(full).collect()
  }

  /// `network.name`: what the node calls itself to others.
  pub fn node_name(&self) -> Result<Option<String>, NodeError> {
    Ok(match self.get("network.name", Scope::Global)?.0 {
      Value::Text(name) => Some(name),
      _ => None,
    })
  }

  /// `network.seeds`.
  pub(crate) fn own_seeds(&self) -> Result<Vec<String>, NodeError> {
    self.list("network.seeds")
  }

  /// The seeds the node joins through: `network.seeds`, and the seeds of the
  /// public network while `network.public_network` is on.
  pub(crate) fn seed_invites(&self) -> Result<Vec<String>, NodeError> {
    let mut seeds = self.own_seeds()?;
    if self.public_network()? {
      seeds.extend(
        kimquy_net::bootstrap::PUBLIC_SEEDS
          .iter()
          .map(|s| s.to_string()),
      );
    }
    Ok(seeds)
  }

  /// `network.public_network`: whether the node joins the public Kimquy
  /// network through the seeds and relays built into the program.
  fn public_network(&self) -> Result<bool, NodeError> {
    self.flag("network.public_network", Scope::Global)
  }

  /// The host and port of each relay the node uses.
  pub(crate) fn relay_endpoints(&self) -> Vec<(String, u16)> {
    let relays = self.list("network.relays").unwrap_or_default();
    relays
      .iter()
      .filter_map(|url| kimquy_wire::bridge::relay_endpoint(url).ok())
      .collect()
  }

  /// `reputation.share`: whether peers may read this node's signed ratings.
  pub fn shares_ratings(&self) -> Result<bool, NodeError> {
    self.flag("reputation.share", Scope::Global)
  }

  /// The public keys in `reputation.trusted`.
  pub fn trusted_nodes(&self) -> Result<Vec<[u8; 32]>, NodeError> {
    self
      .list("reputation.trusted")?
      .iter()
      .map(|key| {
        kimquy_content::read_hex(key).ok_or_else(|| {
          config_error(format!(
            "reputation.trusted: {key} is not a node's public key, as kimquy run prints it"
          ))
        })
      })
      .collect()
  }

  /// The ContentIDs in `blocklist.local`.
  pub fn blocklist_local(&self) -> Result<Vec<ContentId>, NodeError> {
    self
      .list("blocklist.local")?
      .iter()
      .map(|id| {
        id.parse()
          .map_err(|_| config_error(format!("blocklist.local: {id} is not a ContentID")))
      })
      .collect()
  }

  /// The blocklist feeds in `blocklist.feeds`.
  pub fn blocklist_feeds(&self) -> Result<Vec<CatalogId>, NodeError> {
    self
      .list("blocklist.feeds")?
      .iter()
      .map(|id| {
        id.parse()
          .map_err(|_| config_error(format!("blocklist.feeds: {id} is not a CatalogID")))
      })
      .collect()
  }

  pub(crate) fn relay_only(&self) -> Result<bool, NodeError> {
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
    let scopes = self.tables();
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

  /// Refuses a `sources.order` that names a source the node does not have.
  fn check_source_order(&self) -> Result<(), NodeError> {
    let plugins = self.plugins()?;
    let scopes = self.tables();
    for value in scopes.filter_map(|values| values.get("sources.order")) {
      let Value::List(names) = value else { continue };
      for name in names {
        let known =
          EXPOSING_SOURCES.contains(&name.as_str()) || plugins.iter().any(|p| &p.name == name);
        if !known {
          return Err(config_error(format!(
            "sources.order names {name}, which is no built-in source or configured plugin"
          )));
        }
      }
    }
    Ok(())
  }

  /// Refuses a source that shows the node's address when the node runs
  /// relay-only.
  fn check_sources(&self) -> Result<(), NodeError> {
    if !self.relay_only()? {
      return Ok(());
    }
    let plugins = self.plugins()?;
    let proxied = self.http_proxy()?.is_some();
    if self.webhook()?.is_some() && !proxied {
      return Err(config_error(
        "alerts.webhook shows the node's address to its server, which network.address = \"relay-only\" forbids without sources.http.proxy".into(),
      ));
    }
    let exposes = |source: &str| {
      (EXPOSING_SOURCES.contains(&source) && !(source == "http" && proxied))
        || plugins
          .iter()
          .any(|p| p.name == source && p.exposes_address)
    };
    let scopes = self.tables();
    for (name, value) in scopes.flatten() {
      let source = name
        .strip_prefix("sources.")
        .and_then(|rest| rest.strip_suffix(".enabled"));
      if name == "bittorrent.seed" && value == &Value::Flag(true) {
        return Err(config_error(
          "bittorrent.seed = true shows the node's address to every peer of the swarm, which network.address = \"relay-only\" forbids".into(),
        ));
      }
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

  /// `sources.http.proxy`: the proxy the HTTP source uses, if any.
  pub fn http_proxy(&self) -> Result<Option<String>, NodeError> {
    match self.get("sources.http.proxy", Scope::Global)?.0 {
      Value::Text(url) => Ok(Some(url)),
      _ => Ok(None),
    }
  }

  /// `sources.http.local_addresses`: whether the HTTP source calls servers on
  /// this machine and its networks.
  pub fn http_local(&self) -> Result<bool, NodeError> {
    self.flag("sources.http.local_addresses", Scope::Global)
  }

  /// Whether the external source `name` may be used for `catalog`:
  /// `sources.<name>.enabled`, or by default whether the node has a public
  /// address.
  pub fn source_enabled(&self, name: &str, scope: Scope) -> Result<bool, NodeError> {
    self.flag(&format!("sources.{name}.enabled"), scope)
  }

  /// Whether the external source `name` may be used for `catalog` and
  /// `purpose`: it is enabled, and `sources.<name>.fetch_for_readers` or
  /// `.fetch_for_healing` is on.
  pub fn source_used(
    &self,
    name: &str,
    scope: Scope,
    purpose: SourcePurpose,
  ) -> Result<bool, NodeError> {
    let flag = match purpose {
      SourcePurpose::Reading => "fetch_for_readers",
      SourcePurpose::Healing => "fetch_for_healing",
    };
    Ok(self.source_enabled(name, scope)? && self.flag(&format!("sources.{name}.{flag}"), scope)?)
  }

  /// `sources.order` for `catalog`.
  pub fn source_order(&self, catalog: CatalogId) -> Result<Vec<String>, NodeError> {
    self.list_in("sources.order", Scope::Catalog(catalog))
  }

  /// `sources.<name>.rate` for `catalog`: bytes per second; 0 for no limit.
  pub fn source_rate(&self, name: &str, catalog: CatalogId) -> Result<u64, NodeError> {
    self.number(&format!("sources.{name}.rate"), Scope::Catalog(catalog))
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

  /// Whether `storage.pin = "full"` keeps the files in `scope` whole.
  pub fn pins_whole_files(&self, scope: Scope) -> Result<bool, NodeError> {
    Ok(matches!(
      self.get("storage.pin", scope)?.0,
      Value::Text(word) if word == "full"
    ))
  }

  /// `healing.transfers` for `catalog`: groups its replication works on side
  /// by side, each fetching a shard.
  pub fn healing_transfers(&self, catalog: CatalogId) -> Result<usize, NodeError> {
    let transfers = self.number("healing.transfers", Scope::Catalog(catalog))?;
    Ok(transfers.clamp(1, MOST_TRANSFERS) as usize)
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
    for option in OPTIONS.iter().filter(|o| match scope {
      Scope::Global => true,
      Scope::Catalog(_) => o.catalog,
      Scope::File(..) => o.file,
    }) {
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

  /// The options in [`Applies::Restart`] that `new` sets to another value,
  /// in any table: what a running node cannot take from `new` until it
  /// restarts.
  pub fn restart_changes(&self, new: &Self) -> Result<Vec<String>, NodeError> {
    let plugins: BTreeSet<String> = self
      .plugins()?
      .into_iter()
      .chain(new.plugins()?)
      .map(|plugin| plugin.name)
      .collect();
    let mut changed = BTreeSet::new();
    for option in OPTIONS.iter().filter(|o| o.applies == Applies::Restart) {
      let names: Vec<String> = if option.name.contains(PLUGIN) {
        plugins
          .iter()
          .map(|plugin| option.name.replace(PLUGIN, plugin))
          .collect()
      } else {
        vec![option.name.to_string()]
      };
      for name in names {
        if self.get(&name, Scope::Global)?.0 != new.get(&name, Scope::Global)?.0
          || differs_in_tables(&self.catalogs, &new.catalogs, &name)
          || differs_in_tables(&self.files, &new.files, &name)
        {
          changed.insert(name);
        }
      }
    }
    Ok(changed.into_iter().collect())
  }

  /// The options that only a person on the node's machine may change and that
  /// `new` sets to another value.
  pub fn on_machine_changes(&self, new: &Self) -> Result<Vec<&'static str>, NodeError> {
    let mut changed = Vec::new();
    for option in OPTIONS.iter().filter(|o| o.on_machine()) {
      let value = |config: &Self| Ok::<_, NodeError>(config.get(option.name, Scope::Global)?.0);
      if value(self)? != value(new)? {
        changed.push(option.name);
      }
    }
    Ok(changed)
  }

  /// `new` with the PDF reader of this configuration, which the program
  /// that runs the node sets and the file does not.
  pub(crate) fn carry_pdf_reader(&self, mut new: Self) -> Self {
    new.pdf_reader = self.pdf_reader.clone();
    new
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
      local_addresses: self.flag("network.local_addresses", Scope::Global)?,
      seeds: self.seed_invites()?,
      proxy: None,
      serve: ServeLimits {
        upload_rate: self.number("serve.upload_rate", Scope::Global)?,
        reader_rate: self.number("serve.reader_rate", Scope::Global)?,
        peer_rate: self.number("serve.peer_rate", Scope::Global)?,
        work_bits: u32::try_from(self.number("serve.work_bits", Scope::Global)?)
          .map_err(|_| config_error("serve.work_bits is too large".into()))?,
        peer_requests: self.number("serve.peer_requests", Scope::Global)?,
        ban_time: self.number("serve.ban_time", Scope::Global)?,
      },
    })
  }
}
