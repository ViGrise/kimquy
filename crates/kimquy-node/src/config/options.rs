//! The table of declared options and the matching of option names.

use super::{NodeConfig, OPEN_LICENSES, Scope, Value};

#[derive(Clone, Copy)]
pub(super) enum Kind {
  Word(&'static [&'static str]),
  SocketAddr,
  List,
  Count,
  Size,
  Seconds,
  Flag,
  File,
  Folder,
  Proxy,
  /// The address of a web service.
  Url,
  /// A name shown to others.
  Name,
}

/// When a changed value takes effect in a running node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applies {
  /// The node reads the option each time it uses it, or restarts the part
  /// that uses it, so a reload applies it.
  Live,
  /// The node reads the option as it starts, so it applies after a restart.
  Restart,
}

/// A declared option.
pub struct OptionSpec {
  /// Its name, as written in the file. `<plugin>` stands for the name of a
  /// source plugin, which starts with `x-`.
  pub name: &'static str,
  /// When a changed value takes effect.
  pub applies: Applies,
  pub(super) kind: Kind,
  pub(super) catalog: bool,
  /// Whether a `[file."<ContentID>"]` table may set it.
  pub(super) file: bool,
  /// Its default, which may follow from other options of the same file.
  pub(super) default: fn(&NodeConfig) -> Value,
}

/// Options that only a person on the node's machine may change, in the
/// configuration file. Whoever has the access token of the web interface
/// changes every other one, so these hold what the token alone must not give.
const ON_MACHINE: &[&str] = &["web.terminal", "alerts.webhook"];

impl OptionSpec {
  /// Whether the option is changed on the node's machine alone.
  pub fn on_machine(&self) -> bool {
    ON_MACHINE.contains(&self.name)
  }
}

/// Every operator option this node understands.
pub const OPTIONS: &[OptionSpec] = &[
  OptionSpec {
    name: "network.address",
    applies: Applies::Restart,
    kind: Kind::Word(&["public", "relay-only"]),
    catalog: false,
    file: false,
    default: |_| Value::Text("public".into()),
  },
  OptionSpec {
    name: "network.public_network",
    applies: Applies::Restart,
    kind: Kind::Flag,
    catalog: false,
    file: false,
    default: |_| Value::Flag(true),
  },
  OptionSpec {
    name: "network.relays",
    applies: Applies::Restart,
    kind: Kind::List,
    catalog: false,
    file: false,
    default: |config| {
      let public = config.get("network.public_network", Scope::Global);
      if matches!(public, Ok((Value::Flag(false), _))) {
        Value::List(vec![])
      } else {
        let relays = kimquy_net::bootstrap::PUBLIC_RELAYS.iter();
        Value::List(relays.map(|url| url.to_string()).collect())
      }
    },
  },
  OptionSpec {
    name: "network.seeds",
    applies: Applies::Live,
    kind: Kind::List,
    catalog: false,
    file: false,
    default: |_| Value::List(vec![]),
  },
  OptionSpec {
    name: "network.name",
    applies: Applies::Live,
    kind: Kind::Name,
    catalog: false,
    file: false,
    default: |_| Value::None,
  },
  OptionSpec {
    name: "network.bind",
    applies: Applies::Restart,
    kind: Kind::SocketAddr,
    catalog: false,
    file: false,
    default: |_| Value::None,
  },
  OptionSpec {
    name: "network.transport",
    applies: Applies::Restart,
    kind: Kind::Word(&["direct", "obfs4", "snowflake"]),
    catalog: false,
    file: false,
    default: |_| Value::Text("direct".into()),
  },
  // Bridge lines: `<transport> <ip:port> <relay URL> [key=value ...]`.
  OptionSpec {
    name: "network.bridges",
    applies: Applies::Restart,
    kind: Kind::List,
    catalog: false,
    file: false,
    default: |_| Value::List(vec![]),
  },
  // The pluggable transport program, such as lyrebird for obfs4.
  OptionSpec {
    name: "network.transport_command",
    applies: Applies::Restart,
    kind: Kind::File,
    catalog: false,
    file: false,
    default: |_| Value::None,
  },
  // IP data files in the MaxMind DB format, such as DB-IP's IP to Country
  // Lite and IP to ASN Lite, to check where holders are.
  OptionSpec {
    name: "ip_data.country_file",
    applies: Applies::Live,
    kind: Kind::File,
    catalog: false,
    file: false,
    default: |_| Value::None,
  },
  OptionSpec {
    name: "ip_data.network_file",
    applies: Applies::Live,
    kind: Kind::File,
    catalog: false,
    file: false,
    default: |_| Value::None,
  },
  OptionSpec {
    name: "ip_data.download",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: false,
    file: false,
    default: |config| Value::Flag(config.public_network().unwrap_or(true)),
  },
  // Cities of IP addresses, for the map of the interface alone.
  OptionSpec {
    name: "ip_data.city",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: false,
    file: false,
    default: |_| Value::Flag(false),
  },
  OptionSpec {
    name: "ip_data.city_file",
    applies: Applies::Live,
    kind: Kind::File,
    catalog: false,
    file: false,
    default: |_| Value::None,
  },
  // ContentIDs the node refuses to store or serve, and the blocklist feeds,
  // by CatalogID, whose entries it refuses too.
  OptionSpec {
    name: "blocklist.local",
    applies: Applies::Live,
    kind: Kind::List,
    catalog: false,
    file: false,
    default: |_| Value::List(vec![]),
  },
  OptionSpec {
    name: "blocklist.feeds",
    applies: Applies::Live,
    kind: Kind::List,
    catalog: false,
    file: false,
    default: |_| Value::List(vec![]),
  },
  OptionSpec {
    name: "network.dht_per_range",
    applies: Applies::Restart,
    kind: Kind::Count,
    catalog: false,
    file: false,
    default: |_| Value::Number(kimquy_net::DEFAULT_DHT_PER_RANGE as u64),
  },
  // On the public network these addresses reach nobody and tell strangers
  // about the operator's own network.
  OptionSpec {
    name: "network.local_addresses",
    applies: Applies::Restart,
    kind: Kind::Flag,
    catalog: false,
    file: false,
    default: |config| Value::Flag(!config.public_network().unwrap_or(true)),
  },
  // Nothing is stored for others unless the operator gives space.
  OptionSpec {
    name: "storage.quota",
    applies: Applies::Live,
    kind: Kind::Size,
    catalog: true,
    file: false,
    default: |_| Value::Number(0),
  },
  // `open` stands for every SPDX license and public domain; `unknown` and
  // `LicenseRef-own-work` replicate only when listed (runtime invariant 3).
  // Whether the whole files of a catalog the node publishes count against
  // its quota. Off, the quota is all for holding shards and pins for the
  // network, and the publisher's own files take no part of it.
  OptionSpec {
    name: "storage.count_published",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: true,
    file: false,
    default: |_| Value::Flag(false),
  },
  // `full` keeps every file of a catalog whole, as ordinary files under
  // `store/files/`, within the catalog's quota.
  OptionSpec {
    name: "storage.pin",
    applies: Applies::Live,
    kind: Kind::Word(&["none", "full"]),
    catalog: true,
    file: true,
    default: |_| Value::Text("none".into()),
  },
  OptionSpec {
    name: "licenses.allow",
    applies: Applies::Live,
    kind: Kind::List,
    catalog: true,
    file: false,
    default: |_| Value::List(vec![OPEN_LICENSES.into()]),
  },
  // Whether files a followed catalog adds wait for the operator's approval
  // before the node holds and reads them.
  OptionSpec {
    name: "updates.lock",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: true,
    file: false,
    default: |_| Value::Flag(true),
  },
  OptionSpec {
    name: "audits.enabled",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: true,
    file: false,
    default: |_| Value::Flag(true),
  },
  // Built-in sources are on with a public address and off in relay-only
  // mode, where they would show the node's address to third parties.
  OptionSpec {
    name: "sources.http.enabled",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: true,
    file: true,
    default: |config| Value::Flag(!config.relay_only().unwrap_or(false)),
  },
  // The proxy the HTTP source reaches servers through, such as Tor's SOCKS port.
  OptionSpec {
    name: "sources.http.proxy",
    applies: Applies::Live,
    kind: Kind::Proxy,
    catalog: false,
    file: false,
    default: |_| Value::None,
  },
  // Publishers write the URLs, so on the public network they lead to public
  // servers alone.
  OptionSpec {
    name: "sources.http.local_addresses",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: false,
    file: false,
    default: |config| Value::Flag(!config.public_network().unwrap_or(true)),
  },
  OptionSpec {
    name: "sources.http.fetch_for_readers",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: true,
    file: true,
    default: |_| Value::Flag(true),
  },
  OptionSpec {
    name: "sources.http.fetch_for_healing",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: true,
    file: true,
    default: |_| Value::Flag(true),
  },
  // BitTorrent stays off until enabled: a swarm shows every peer's address
  // to every other peer, which a public operator may not want either.
  OptionSpec {
    name: "sources.bittorrent.enabled",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: true,
    file: true,
    default: |_| Value::Flag(false),
  },
  OptionSpec {
    name: "sources.bittorrent.fetch_for_readers",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: true,
    file: true,
    default: |_| Value::Flag(true),
  },
  OptionSpec {
    name: "sources.bittorrent.fetch_for_healing",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: true,
    file: true,
    default: |_| Value::Flag(true),
  },
  OptionSpec {
    name: "sources.iroh-blobs.enabled",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: true,
    file: true,
    default: |config| Value::Flag(!config.relay_only().unwrap_or(false)),
  },
  OptionSpec {
    name: "sources.iroh-blobs.fetch_for_readers",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: true,
    file: true,
    default: |_| Value::Flag(true),
  },
  OptionSpec {
    name: "sources.iroh-blobs.fetch_for_healing",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: true,
    file: true,
    default: |_| Value::Flag(true),
  },
  // A reader waits `reader_wait` seconds for a group from holders, plus the
  // time the group takes at `reader_min_rate` bytes per second, then reads
  // it from the file's sources. A rate of 0 waits for holders.
  // Bytes per second each source may deliver; 0 for no limit.
  OptionSpec {
    name: "sources.http.rate",
    applies: Applies::Live,
    kind: Kind::Size,
    catalog: true,
    file: false,
    default: |_| Value::Number(0),
  },
  OptionSpec {
    name: "sources.bittorrent.rate",
    applies: Applies::Live,
    kind: Kind::Size,
    catalog: true,
    file: false,
    default: |_| Value::Number(0),
  },
  OptionSpec {
    name: "sources.iroh-blobs.rate",
    applies: Applies::Live,
    kind: Kind::Size,
    catalog: true,
    file: false,
    default: |_| Value::Number(0),
  },
  OptionSpec {
    name: "sources.<plugin>.rate",
    applies: Applies::Live,
    kind: Kind::Size,
    catalog: true,
    file: false,
    default: |_| Value::Number(0),
  },
  // The order sources are tried in after the catalog's holders; sources it
  // leaves out come after, in the order the record lists them.
  OptionSpec {
    name: "sources.order",
    applies: Applies::Live,
    kind: Kind::List,
    catalog: true,
    file: false,
    default: |_| {
      Value::List(vec![
        "iroh-blobs".into(),
        "bittorrent".into(),
        "http".into(),
      ])
    },
  },
  OptionSpec {
    name: "sources.reader_wait",
    applies: Applies::Live,
    kind: Kind::Seconds,
    catalog: true,
    file: false,
    default: |_| Value::Number(5),
  },
  OptionSpec {
    name: "sources.reader_min_rate",
    applies: Applies::Live,
    kind: Kind::Size,
    catalog: true,
    file: false,
    default: |_| Value::Number(256 << 10),
  },
  // Source plugins are programs the operator names; each is off until
  // enabled, and is assumed to show the node's address until the operator
  // states otherwise.
  OptionSpec {
    name: "sources.<plugin>.command",
    applies: Applies::Live,
    kind: Kind::File,
    catalog: false,
    file: false,
    default: |_| Value::None,
  },
  OptionSpec {
    name: "sources.<plugin>.exposes_address",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: false,
    file: false,
    default: |_| Value::Flag(true),
  },
  OptionSpec {
    name: "sources.<plugin>.enabled",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: true,
    file: true,
    default: |_| Value::Flag(false),
  },
  OptionSpec {
    name: "sources.<plugin>.fetch_for_readers",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: true,
    file: true,
    default: |_| Value::Flag(true),
  },
  OptionSpec {
    name: "sources.<plugin>.fetch_for_healing",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: true,
    file: true,
    default: |_| Value::Flag(true),
  },
  // Seeding the torrents of the whole files a catalog's node keeps. A swarm
  // shows every peer's address, so it waits for the operator, as the
  // BitTorrent source does.
  OptionSpec {
    name: "bittorrent.seed",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: true,
    file: true,
    default: |_| Value::Flag(false),
  },
  // What a node gives back to the swarm of a file it read through BitTorrent:
  // percent of the bytes it took, and the seconds after which it stops anyway.
  OptionSpec {
    name: "bittorrent.seed_ratio",
    applies: Applies::Live,
    kind: Kind::Size,
    catalog: true,
    file: false,
    default: |_| Value::Number(100),
  },
  OptionSpec {
    name: "bittorrent.seed_time",
    applies: Applies::Live,
    kind: Kind::Seconds,
    catalog: true,
    file: false,
    default: |_| Value::Number(24 * 60 * 60),
  },
  // The address and port the BitTorrent client accepts peers on; any when unset.
  OptionSpec {
    name: "bittorrent.bind",
    applies: Applies::Live,
    kind: Kind::SocketAddr,
    catalog: false,
    file: false,
    default: |_| Value::None,
  },
  // Whether peers may read the signed list of holders that pass this node's
  // audits, and the nodes, by public key, whose lists count with this one.
  OptionSpec {
    name: "reputation.share",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: false,
    file: false,
    default: |_| Value::Flag(true),
  },
  OptionSpec {
    name: "reputation.trusted",
    applies: Applies::Live,
    kind: Kind::List,
    catalog: false,
    file: false,
    default: |_| Value::List(vec![]),
  },
  // Whether other nodes may fetch the shards of files this node read, and the
  // disk those shards may take; 0 keeps none.
  OptionSpec {
    name: "sharing.reads",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: true,
    file: false,
    default: |_| Value::Flag(true),
  },
  OptionSpec {
    name: "sharing.cache",
    applies: Applies::Live,
    kind: Kind::Size,
    catalog: false,
    file: false,
    default: |_| Value::Number(10 << 30),
  },
  // Disk for the groups of files that mounts have read; 0 keeps none.
  OptionSpec {
    name: "cache.mount_size",
    applies: Applies::Live,
    kind: Kind::Size,
    catalog: false,
    file: false,
    default: |_| Value::Number(1 << 30),
  },
  // Memory for the groups a read fetches ahead of the one it writes.
  OptionSpec {
    name: "cache.read_ahead",
    applies: Applies::Live,
    kind: Kind::Size,
    catalog: false,
    file: false,
    default: |_| Value::Number(64 << 20),
  },
  // Whether the text of files the node keeps whole is indexed for search.
  OptionSpec {
    name: "search.index_content",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: true,
    file: false,
    default: |_| Value::Flag(false),
  },
  // BitTorrent peers asked first for every torrent, as IP addresses with ports.
  OptionSpec {
    name: "bittorrent.peers",
    applies: Applies::Live,
    kind: Kind::List,
    catalog: false,
    file: false,
    default: |_| Value::List(vec![]),
  },
  // Bytes per second the BitTorrent client uploads and downloads; 0 for no limit.
  OptionSpec {
    name: "bittorrent.upload_rate",
    applies: Applies::Live,
    kind: Kind::Size,
    catalog: false,
    file: false,
    default: |_| Value::Number(0),
  },
  OptionSpec {
    name: "bittorrent.download_rate",
    applies: Applies::Live,
    kind: Kind::Size,
    catalog: false,
    file: false,
    default: |_| Value::Number(0),
  },
  // Bytes per second the node serves on the fetch protocol: in total, to
  // every peer that is not an audited holder together, and to each such
  // peer; 0 for no limit. Audited holders draw on the total alone.
  OptionSpec {
    name: "serve.upload_rate",
    applies: Applies::Live,
    kind: Kind::Size,
    catalog: false,
    file: false,
    default: |_| Value::Number(0),
  },
  OptionSpec {
    name: "serve.reader_rate",
    applies: Applies::Live,
    kind: Kind::Size,
    catalog: false,
    file: false,
    default: |_| Value::Number(0),
  },
  OptionSpec {
    name: "serve.peer_rate",
    applies: Applies::Live,
    kind: Kind::Size,
    catalog: false,
    file: false,
    default: |_| Value::Number(0),
  },
  // Zero bits of the work a reader proves for its full share while readers
  // queue for `serve.reader_rate`; 0 asks for none.
  OptionSpec {
    name: "serve.work_bits",
    applies: Applies::Live,
    kind: Kind::Size,
    catalog: false,
    file: false,
    default: |_| Value::Number(0),
  },
  // Requests a peer that is not an audited holder may make in a minute, on
  // all protocols together, before it is banned; 0 for no limit.
  OptionSpec {
    name: "serve.peer_requests",
    applies: Applies::Live,
    kind: Kind::Size,
    catalog: false,
    file: false,
    default: |_| Value::Number(0),
  },
  // How long a peer is turned away after repeated malformed messages or too
  // many requests; 0 bans nobody.
  OptionSpec {
    name: "serve.ban_time",
    applies: Applies::Live,
    kind: Kind::Seconds,
    catalog: false,
    file: false,
    default: |_| Value::Number(600),
  },
  // Where `kimquy run` serves the web interface and its API, nowhere when
  // unset, and the folder with the interface's files, the installed ones when
  // unset.
  OptionSpec {
    name: "web.listen",
    applies: Applies::Restart,
    kind: Kind::SocketAddr,
    catalog: false,
    file: false,
    default: |_| Value::None,
  },
  OptionSpec {
    name: "web.files",
    applies: Applies::Restart,
    kind: Kind::Folder,
    catalog: false,
    file: false,
    default: |_| Value::None,
  },
  // Folders besides the publish folders whose files the interface shows and
  // changes.
  OptionSpec {
    name: "files.folders",
    applies: Applies::Live,
    kind: Kind::List,
    catalog: false,
    file: false,
    default: |_| Value::List(vec![]),
  },
  // Whether the web interface opens a shell of the node's machine, under the
  // node's account.
  OptionSpec {
    name: "web.terminal",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: false,
    file: false,
    default: |_| Value::Flag(false),
  },
  // Where `kimquy run` serves a page for guests, who need no access token
  // and can only look, nowhere when unset.
  OptionSpec {
    name: "guest.listen",
    applies: Applies::Restart,
    kind: Kind::SocketAddr,
    catalog: false,
    file: false,
    default: |_| Value::None,
  },
  // Whether guests see a catalog, and which of its files they may download:
  // none, those the node keeps whole, or also those it reads for them from
  // other holders.
  OptionSpec {
    name: "guest.show",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: true,
    file: false,
    default: |_| Value::Flag(false),
  },
  OptionSpec {
    name: "guest.downloads",
    applies: Applies::Live,
    kind: Kind::Word(&["none", "whole", "all"]),
    catalog: true,
    file: false,
    default: |_| Value::Text("whole".into()),
  },
  // What guests see of the node itself: its ID, version, space and how many
  // nodes it knows; the countries of those nodes; and its invite.
  OptionSpec {
    name: "guest.show_node",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: false,
    file: false,
    default: |_| Value::Flag(false),
  },
  OptionSpec {
    name: "guest.show_map",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: false,
    file: false,
    default: |_| Value::Flag(false),
  },
  OptionSpec {
    name: "guest.show_invite",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: false,
    file: false,
    default: |_| Value::Flag(false),
  },
  // Bytes per second of all downloads of guests together, and of each one; 0
  // for no limit. Then how many may run side by side.
  OptionSpec {
    name: "guest.total_rate",
    applies: Applies::Live,
    kind: Kind::Size,
    catalog: false,
    file: false,
    default: |_| Value::Number(0),
  },
  OptionSpec {
    name: "guest.download_rate",
    applies: Applies::Live,
    kind: Kind::Size,
    catalog: false,
    file: false,
    default: |_| Value::Number(0),
  },
  OptionSpec {
    name: "guest.downloads_at_once",
    applies: Applies::Live,
    kind: Kind::Count,
    catalog: false,
    file: false,
    default: |_| Value::Number(8),
  },
  // Threads that encode files and compute placement; 0 for half of the
  // machine's.
  OptionSpec {
    name: "compute.threads",
    applies: Applies::Live,
    kind: Kind::Size,
    catalog: false,
    file: false,
    default: |_| Value::Number(0),
  },
  OptionSpec {
    name: "healing.enabled",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: true,
    file: false,
    default: |_| Value::Flag(true),
  },
  // Bytes per second each catalog's replication may fetch; 0 for no limit.
  OptionSpec {
    name: "healing.bandwidth",
    applies: Applies::Live,
    kind: Kind::Size,
    catalog: true,
    file: false,
    default: |_| Value::Number(0),
  },
  // Groups each catalog's replication works on side by side.
  OptionSpec {
    name: "healing.transfers",
    applies: Applies::Live,
    kind: Kind::Count,
    catalog: true,
    file: false,
    default: |_| Value::Number(8),
  },
  // Whether the node looks once a day for a newer release.
  OptionSpec {
    name: "releases.check",
    applies: Applies::Live,
    kind: Kind::Flag,
    catalog: false,
    file: false,
    default: |config| Value::Flag(config.public_network().unwrap_or(true)),
  },
  // Where messages for the operator are posted. The node calls this address
  // from its own machine, so the access token alone does not change it.
  OptionSpec {
    name: "alerts.webhook",
    applies: Applies::Live,
    kind: Kind::Url,
    catalog: false,
    file: false,
    default: |_| Value::None,
  },
  // What the program that runs the node writes about its work.
  OptionSpec {
    name: "log.level",
    applies: Applies::Restart,
    kind: Kind::Word(&["error", "warn", "info", "debug", "trace"]),
    catalog: false,
    file: false,
    default: |_| Value::Text("info".into()),
  },
  // Folder of the daily log files; the folder `logs` of the store otherwise.
  OptionSpec {
    name: "log.folder",
    applies: Applies::Restart,
    kind: Kind::Folder,
    catalog: false,
    file: false,
    default: |_| Value::None,
  },
  // Whether events also go to daily files.
  OptionSpec {
    name: "log.files",
    applies: Applies::Restart,
    kind: Kind::Flag,
    catalog: false,
    file: false,
    default: |_| Value::Flag(true),
  },
  // Daily log files that stay.
  OptionSpec {
    name: "log.keep",
    applies: Applies::Restart,
    kind: Kind::Count,
    catalog: false,
    file: false,
    default: |_| Value::Number(14),
  },
];

/// The placeholder for a plugin's name in [`OptionSpec::name`].
pub(super) const PLUGIN: &str = "<plugin>";

pub(super) fn spec(name: &str) -> Option<&'static OptionSpec> {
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
pub(super) fn plugin_of(name: &str) -> Option<&str> {
  let plugin = name.strip_prefix("sources.")?.split('.').next()?;
  is_plugin_name(plugin).then_some(plugin)
}
