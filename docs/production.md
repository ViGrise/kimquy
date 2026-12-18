# Running a node

This page covers what an operator or publisher does on a machine: publishing, relay-only operation, transports and bridges, IP data files, quotas and subscriptions, browsing the store and monitoring. The options are in [configuration](configuration.md), and the store folder is in [storage](storage.md#store-folder).

## Publishing

| Folder | Holds | Who decides content |
| --- | --- | --- |
| Publish folder (e.g. `~/Kimquy/data`) | The user's own files to share | The user: files go into a catalog they sign |
| Store folder (e.g. `~/Kimquy/store`) | Shards and whole files of subscribed catalogs ([store folder](storage.md#store-folder)) | The node, within the quota the user sets |

Files enter a catalog one at a time through the publish API (`kimquy publish`), which needs a license, keeps one whole copy in the store and signs a new branch version, and leave it through `kimquy unpublish`, which signs a tombstone. `kimquy import <folder>` takes the files a catalog lists from a folder or drive without the network.

Publish folders are designed and not built yet. A publish folder is declared in the configuration file:

```toml
[[folder]]
path = "~/Kimquy/data"
mode = "publish"
default_license = "CC-BY-4.0"
```

- Watched with the `notify` crate; new or changed files are chunked, hashed and get a ContentID.
- No copy: the node indexes hashes in `redb` and serves from the original file; rehash when size or mtime changes. Changed content means a new ContentID and a new catalog version.
- Files without any license (including the folder default) stay pending and are not published.
- Deleting a file asks whether to issue a tombstone.
- Only files inside the folder are shared; symlinks leading outside are not followed; `.kimquyignore` excludes temp files.

### Creating a catalog and the recovery key

Creating a catalog writes its recovery key to a new file the operator names and then moves offline; the store folder never holds it. The owner key of each catalog the node publishes stays in the store folder, readable by its owner only. See [keys and identity](catalogs.md#keys-and-identity) for what each key does.

### Control channel

Commands that change catalogs reach a running node through its control channel: the node listens on a loopback TCP port and writes the port and a random cookie to `control` in the store folder, readable by its owner only, and each request carries the cookie. The node applies changes one at a time, each as a new version of its branch, and runs an upkeep round after each so the change reaches the network. With no node running, a command opens the store itself.

## Relay-only operation

To keep a node's address private, set `network.address = "relay-only"` and choose the relays with `network.relays` and `network.home_relay`. [Relay-fronted storage nodes](network.md#relay-fronted-storage-nodes) describes what the node does and what the relay sees, and [validation](configuration.md#validation) describes how the configuration is checked.

## Pluggable transports and bridges

The operator installs the transport program and names it in `network.transport_command`; `network.transport` selects `obfs4` or `snowflake` and `network.bridges` lists the bridges ([how transports work](network.md#pluggable-transports)).

- A node with a transport must be relay-only, and every relay in `network.relays` must have a bridge, so no connection bypasses the transport; the configuration is refused otherwise.
- A bridge line is `<transport> <ip:port> <relay URL> [key=value ...]`, for example `obfs4 192.0.2.3:443 https://relay.example.org cert=... iat-mode=0`.

## IP data files

A node with IP data checks the locations that holders declare ([diversity limit](replication.md#declared-and-checked-locations)). The operator names the country and network files in `ip_data.country_file` and `ip_data.network_file`, in the MaxMind DB format. The IP data the project recommends is DB-IP's IP to Country Lite and IP to ASN Lite (CC BY 4.0), which the operator downloads; a node never fetches it itself.

## External sources and BitTorrent

HTTP and iroh-blobs sources are on for a node with a public address, so readers and healing can fetch from the archives and providers that catalog records name ([external sources](sources.md)). The BitTorrent source is off until the operator sets `sources.bittorrent.enabled = true`, globally or per catalog: a BitTorrent swarm shows the address of every peer to every other peer, including parties that watch swarms for copyright claims, and an operator such as a library or university may not want its address listed there even for lawful content. While it reads a `btih` source, the node joins the Mainline DHT and the swarm, and it may upload pieces to other peers until the read ends.

## Serving limits

Reading is open to any peer, and a node that only reads is welcome, so a holder protects its upload with limits on what it serves rather than by refusing readers. `serve.upload_rate` caps everything the node serves on the fetch protocol, `serve.reader_rate` caps what it serves to all peers that are not audited holders together, and `serve.peer_rate` caps each such peer ([configuration](configuration.md#serve)). A holder that passed an audit of this node is served under `serve.upload_rate` alone, so self-healing keeps moving while readers wait for their share. Audit answers and DHT messages are small and not limited.

## Quotas and subscriptions

Each `[catalog."<catalog-id>"]` table subscribes the node to that catalog, and `storage.quota` sets the space the node gives it. `kimquy catalog follow <catalog-id> [--quota <size>]` adds the table, and in a terminal it asks for the space when `--quota` is not given; `kimquy run` reminds an operator whose node follows no catalog. `storage.pin = "full"` keeps a catalog's files whole as ordinary files under `store/files/`, for an anchor node that holds a whole collection. The files a node publishes do not count against the quota unless `storage.count_published` is on, so the quota stays free for the network. A catalog with `storage.quota = 0` is metadata only: searchable and readable, with nothing held. `licenses.allow` limits which licenses the node holds, and `blocklist.feeds` and `blocklist.local` name the content it refuses ([removal and complaints](catalogs.md#removal-and-complaints)).

```toml
[catalog."<catalog-id>"]
storage.quota = 0   # searchable and readable, nothing held
```

## Browsing the store

The store holds shards, not whole files, so it is browsed through catalogs:

- `kimquy search <query>`: searches the subscribed catalogs ([search](catalogs.md#search)).
- `kimquy get <content-id> --out <file>`: reads a file that a catalog the node keeps lists, metadata-only subscriptions included: shards from the store first, then from the catalog's holders by their `held` answers, then whole groups from the file's external sources. The file is rebuilt, checked against the ContentID and only then written under its name; an existing file is never overwritten. A running node answers it over the control channel.
The commands below `kimquy get` are designed and not built yet; pinning itself works through `storage.pin` in the configuration.

- `kimquy store ls [--catalog <catalog-id>]`: per catalog, file name, license, shards held locally and the lowest live shard count of any group.
- `kimquy mount <dir>`: read-only virtual filesystem (FUSE via `fuser` on Linux/macOS, WinFsp on Windows). Opening a file fetches shards locally and from the network, verifies and reconstructs them, and decompresses the frames that cover each read. Recently read files stay in a bounded cache.
- `kimquy pin <catalog> --full`: sets `storage.pin = "full"` for the catalog, to keep its complete files as ordinary files under `store/files/`, browsable offline by any program. A pinned file replaces the shards of it that the node held: the node stores the file's bytes once and serves those shards from it ([whole files](storage.md#whole-files-on-a-node)).
- `kimquy store reindex`: rebuilds the index from the store folder and checks every shard and whole file.

Browsing is always read-only. Adding or changing content goes through the publish folder so every change is signed and licensed.

## Monitoring

- `kimquy catalog status <catalog>` shows the holders of a catalog, where each is counted, how long each has passed this node's audits, and the files below their durability target ([durability target](replication.md#durability-target)).
- `kimquy catalog needs` lists the catalogs the node follows, and those the directories it follows list, that have fewer holders than shards per group, most in need first, with how many holders have passed this node's audits for a week. An operator with space to give picks from it and follows a catalog with `kimquy catalog follow`.
- A node checks each catalog it publishes once a day, and `kimquy run` prints an alert when the catalog has fewer holders than shards per group, or files below their durability target, with how many only an external source can rebuild.
- `kimquy folder status`, designed with publish folders and not built yet, shows published files and files pending a license.
- `kimquy config show` prints the value in effect for each option and the scope that set it.
