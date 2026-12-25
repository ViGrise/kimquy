# Configuration

Every behavior an operator or publisher may want to change is an option with a scope. Code never branches on a kind of node; a "public node" or a "relay-fronted node" is only a node whose options have those values.

The configuration file defaults to `~/kimquy/kimquy.toml`; see [installation](installation.md#store-folder-and-configuration-file) for the locations. [`config/kimquy.toml`](../config/kimquy.toml), which packages and images install as the first configuration, shows every operator option with its default. Elsewhere a node that finds no file writes this one at its first start, as does the first command that changes an option, with every option left out. Options are in groups: `network`, `ip_data`, `storage`, `updates`, `licenses`, `sources`, `bittorrent`, `sharing`, `serve`, `web`, `guest`, `compute`, `audits`, `healing`, `blocklist`, `reputation`, `cache`, `search` and `log`, followed by the publisher parameters.

```toml
[network]
address = "public"

[storage]
quota = "500 GiB"

[healing]
bandwidth = "5 MiB"

[catalog."<catalog-id>"]
storage.quota = "200 GiB"
sources.http.enabled = false
```

## Scopes

An option is set globally, per catalog in a `[catalog."<catalog-id>"]` table, or per file in a `[file."<content-id>"]` table; the Scopes column of each option lists where it may be set, and the node refuses it elsewhere. The most specific scope that sets an option wins; an option not set anywhere takes its built-in default. A built-in default may follow another option, as source options follow `network.address`, but anything set explicitly is used as set.

`kimquy config show [--catalog <catalog-id>] [--file <content-id>]` prints the value in effect for each option and the scope that set it.

## Validation

A combination that breaks a guarantee is rejected when the configuration loads, with an error that names both options, for example `network.address = "relay-only"` with `bittorrent.seed = true`. Nothing is overridden silently.

## Changing a running node

A running node reads the configuration file again when the desktop app, the web interface, `kimquy catalog follow` or `kimquy pin` changes it, through the control channel ([control channel](production.md#control-channel)). Subscriptions, publish folders, the blocklist and most options take effect at once: the node restarts its external sources and its BitTorrent client when their options change, opens new IP data files, and joins new `network.seeds`. A removed seed leaves the peers the node found through it. The options that set up its network endpoint take effect after a restart: `network.address`, `network.public_network`, `network.relays`, `network.bind`, `network.transport`, `network.bridges`, `network.transport_command`, `network.dht_per_range`, `web.listen` and `web.files`. A change to one of these waits until the operator restarts the node, so a running node is not interrupted by a change: the app, the web interface and the commands name the options that wait, and the restart button of the app or the web interface has the program that runs the node, the desktop app or `kimquy run`, stop it and start it again. `web.listen` and `web.files` take effect when `kimquy run` itself starts again. `kimquy config show` prints the values in the file, which a running node may not use yet.

## Operator options and publisher parameters

- **Operator options** live in the node's configuration file and affect only that node. Each `[catalog."<CatalogID>"]` table subscribes the node to that catalog and holds its catalog-scope options; an empty table subscribes with the global values.
- **Publisher parameters** are signed into the catalog and the layout records, so every holder follows the same values. A publisher sets them per catalog, per publish folder, and per file in a `.kimquy.toml` sidecar. Holders cannot weaken them for content they hold; they only choose whether to hold it.
- **Protocol constants** are fixed by the format version and are not options: BLAKE3, 1 MiB compression frames, 1 KiB audit chunks and 8 chunks per challenge.

## Operator option reference

The node accepts the options that `kimquy config show` prints and refuses any other name.

### `network`

| Operator option | Scopes | Default |
| --- | --- | --- |
| `network.address` (`public`, `relay-only`) | global | `public` |
| `network.public_network` (join the public Kimquy network through the seeds and relays built into the program; off for a private network) | global | on |
| `network.relays` (the node's home relay is the one it reaches fastest) | global | the relays of the public network while `network.public_network` is on, none otherwise |
| `network.transport` (`direct`, `obfs4`, `snowflake`), `network.bridges`, `network.transport_command` (the transport program) | global | `direct` |
| `network.seeds` (invite strings, or DNS names whose TXT records hold invite strings; in addition to the seeds of the public network) | global | none |
| `network.name` (what the node calls itself to the nodes that ask, at most 64 characters; [names](network.md#names)) | global | none |
| `network.bind` (local address and port for direct connections) | global | any |
| `network.dht_per_range` (DHT contacts per bucket from one IP range or relay; raise only on a private network) | global | 2 |
| `network.local_addresses` (list addresses of the local network in the node's [address record](network.md#discovery), which anyone can read on the public network) | global | off while `network.public_network` is on, on otherwise |

### `releases`

| Operator option | Scopes | Default |
| --- | --- | --- |
| `releases.check` (ask GitHub once a day whether a newer release is out; it installs nothing; [monitoring](production.md#monitoring)) | global | on while `network.public_network` is on |

### `alerts`

| Operator option | Scopes | Default |
| --- | --- | --- |
| `alerts.webhook` (address the node posts [alerts](production.md#alerts) to; only this file on the machine and the desktop app change it, and the web interface refuses to; with `network.address = "relay-only"` it needs `sources.http.proxy`) | global | none |

### `ip_data`

| Operator option | Scopes | Default |
| --- | --- | --- |
| `ip_data.country_file`, `ip_data.network_file` (IP to country and IP to ASN files in the MaxMind DB format, such as DB-IP Lite) | global | none: the downloaded files, or without them, holders are counted where they declare |
| `ip_data.city` (place nodes by city on the map of the desktop app and the web interface; downloads DB-IP's city file each month while `ip_data.city_file` names none) | global | off |
| `ip_data.city_file` (IP to city file in the MaxMind DB format) | global | none: the downloaded file |
| `ip_data.download` (download DB-IP Lite each month while no file is named; [IP data files](production.md#ip-data-files)) | global | on while `network.public_network` is on |

### `storage`

| Operator option | Scopes | Default |
| --- | --- | --- |
| `storage.quota` (0 for a metadata-only catalog; shards, and pinned and imported whole files, count against it) | global, catalog | 0 |
| `storage.pin` (`none`, `full`: keep every file whole under `store/files/`, within the quota) | global, catalog, file | `none` |
| `storage.count_published` (whether the whole files of a catalog this node publishes count against its quota) | global, catalog | off: the quota holds shards and pins for the network |

### `updates`

| Operator option | Scopes | Default |
| --- | --- | --- |
| `updates.lock` (whether files a followed catalog adds wait for the operator's approval before the node holds and reads them; [locked catalogs](production.md#locked-catalogs)) | global, catalog | on |

### `licenses`

| Operator option | Scopes | Default |
| --- | --- | --- |
| `licenses.allow` (license ids; `open` for every SPDX license and public domain) | global, catalog | `["open"]`: excludes `unknown` and `LicenseRef-own-work` |

### `sources`

| Operator option | Scopes | Default |
| --- | --- | --- |
| `sources.<name>.enabled`, `.fetch_for_readers`, `.fetch_for_healing` (`<name>` is `http`, `iroh-blobs`, `bittorrent` or a plugin) | global, catalog, file | `enabled`: `http` and `iroh-blobs` on with a public address, off with `relay-only`; `bittorrent` and plugins off. `fetch_for_*`: on |
| `sources.<name>.rate` (bytes per second the source delivers), `sources.order` (source names, tried in this order after the catalog's holders; sources it leaves out come after, in the record's order) | global, catalog | no limit; `["iroh-blobs", "bittorrent", "http"]` |
| `sources.http.proxy` (a `socks5h://` or `http://` proxy for the HTTP source, which relay-only mode needs to use it) | global | none |
| `sources.http.local_addresses` (let the HTTP source call servers on this machine and its networks; publishers write the URLs) | global | off while `network.public_network` is on, on otherwise |
| `sources.reader_wait` (seconds), `sources.reader_min_rate` (bytes per second; 0 waits for holders) | global, catalog | 5; 256 KiB |
| `sources.<plugin>.command`, `sources.<plugin>.exposes_address` (plugins only; `<plugin>` starts with `x-`) | global | none; true |

### `bittorrent`

| Operator option | Scopes | Default |
| --- | --- | --- |
| `bittorrent.seed` (seed the torrents of the whole files and the data shards the node keeps for a catalog; refused with `relay-only`) | global, catalog, file | off |
| `bittorrent.seed_ratio` (percent of the bytes a read took from a swarm that the node gives back by seeding), `bittorrent.seed_time` (seconds after the read at which it stops anyway) | global, catalog | 100; 86400 |
| `bittorrent.bind` (local address and port the BitTorrent client accepts peers on while it seeds or reads from swarms) | global | any |
| `bittorrent.peers` (IP addresses with ports of BitTorrent peers asked first for every torrent) | global | none |
| `bittorrent.upload_rate`, `bittorrent.download_rate` (bytes per second) | global | no limit |

### `sharing`

| Operator option | Scopes | Default |
| --- | --- | --- |
| `sharing.reads` (whether other nodes may fetch the shards of files this node read) | global, catalog | on |
| `sharing.cache` (disk those shards may take; 0 keeps none) | global | 10 GiB |

Others can see which files a node shares ([sharing what a node read](replication.md#sharing-what-a-node-read)).

### `serve`

| Operator option | Scopes | Default |
| --- | --- | --- |
| `serve.upload_rate` (bytes per second the node serves on the fetch protocol, in total) | global | 0: no limit |
| `serve.reader_rate` (bytes per second served to every peer that is not an audited holder, together) | global | 0: no limit |
| `serve.peer_rate` (bytes per second served to each peer that is not an audited holder) | global | 0: no limit |
| `serve.work_bits` (zero bits of the work readers prove for their full share while they queue, 0 to 20; needs `serve.reader_rate`) | global | 0: no work |
| `serve.peer_requests` (requests per minute, on all protocols together, from a peer that is not an audited holder before it is banned; needs `serve.ban_time`) | global | 0: no limit |
| `serve.ban_time` (seconds a peer is turned away after repeated malformed messages or too many requests; 0 bans nobody) | global | 600 |

Holders that passed an audit of this node draw on `serve.upload_rate` alone, so readers cannot hold up the shards that healing needs ([serving limits](production.md#serving-limits)).

### `web`

| Operator option | Scopes | Default |
| --- | --- | --- |
| `web.listen` (address and port where `kimquy run` serves the [web interface](production.md#web-interface) and its API) | global | none: not served |
| `web.files` (folder with the files of the web interface) | global | none: the folder `web` beside the program, or else `../share/kimquy/web` from it, where releases install them; without either, the API alone |
| `web.terminal` (whether the web interface opens a [terminal](production.md#terminal), a shell of the node's machine under the node's account; only this file on the machine changes it, and the web interface refuses to) | global | off |

### `files`

| Operator option | Scopes | Default |
| --- | --- | --- |
| `files.folders` (folders besides the publish folders whose files the [Files page](production.md#files-of-the-nodes-machine) shows and changes, as full paths) | global | none: the publish folders alone |

### `guest`

| Operator option | Scopes | Default |
| --- | --- | --- |
| `guest.listen` (address and port where `kimquy run` serves the [page for guests](production.md#page-for-guests), who need no access token; refused with `network.address = "relay-only"`, and it differs from `web.listen`) | global | none: not served |
| `guest.show` (whether guests see a catalog of files) | global, catalog | off |
| `guest.downloads` (files guests may download: `none`; `whole`, those the node keeps whole; `all`, also those it reads from other holders as a guest asks, under licenses `licenses.allow` accepts) | global, catalog | `whole` |
| `guest.show_node` (whether guests see the ID and version of the node, the space it uses and how many nodes it knows) | global | off |
| `guest.show_map` (whether guests see how many nodes it knows in each country, on a map; needs [`ip_data`](#ip_data)) | global | off |
| `guest.show_invite` (whether guests see the node's invite, with which their nodes join the network through it) | global | off |
| `guest.total_rate` (bytes per second of all downloads of guests together) | global | 0: no limit |
| `guest.download_rate` (bytes per second of each download) | global | 0: no limit |
| `guest.downloads_at_once` (downloads that run side by side; further guests are asked to try again) | global | 8 |

### `compute`

| Operator option | Scopes | Default |
| --- | --- | --- |
| `compute.threads` (threads that hash and encode files to publish and compute placement; encoding takes 40 MiB of memory per thread at the default coding, and up to 320 MiB for files in 8 MiB blocks) | global | 0: half of the machine's threads |

### `audits`

| Operator option | Scopes | Default |
| --- | --- | --- |
| `audits.enabled` | global, catalog | on |

### `healing`

| Operator option | Scopes | Default |
| --- | --- | --- |
| `healing.enabled`, `healing.bandwidth` | global, catalog | on, no limit |
| `healing.transfers` (groups the replication of a catalog works on side by side, each fetching a shard; up to 256) | global, catalog | 8 |

### `blocklist`

| Operator option | Scopes | Default |
| --- | --- | --- |
| `blocklist.local` (ContentIDs), `blocklist.feeds` (CatalogIDs of blocklist feeds) | global | none |

### `reputation`

| Operator option | Scopes | Default |
| --- | --- | --- |
| `reputation.share` (give peers this node's signed [ratings](network.md#sybil-and-poisoning-resistance) of the holders of catalogs it gives space to; a node that only reads has none to give) | global | on |
| `reputation.trusted` (public keys of nodes whose ratings count here, as `kimquy run` logs them) | global | none |

### `cache`

| Operator option | Scopes | Default |
| --- | --- | --- |
| `cache.mount_size` (disk for the groups that [mounts](production.md#mounting) and [guests](production.md#page-for-guests) have read; 0 keeps none) | global | 1 GiB |
| `cache.read_ahead` (memory for the groups a read fetches side by side, one at least) | global | 64 MiB |

### `search`

| Operator option | Scopes | Default |
| --- | --- | --- |
| `search.index_content` (index the text of the files the node keeps whole; [search](catalogs.md#search)) | global, catalog | off |

### `log`

| Operator option | Scopes | Default |
| --- | --- | --- |
| `log.level` (the least important events written: `error`, `warn`, `info`, `debug` or `trace`) | global | `info` |
| `log.files` (whether events also go to a file for each day) | global | on |
| `log.keep` (how many daily files stay) | global | 14 |
| `log.folder` (their folder) | global | none: the folder `logs` of the store folder |

[Logs](production.md#logs) describes what the node writes, and the filter and the JSON format that `kimquy run` takes.

## Publisher parameters

Every parameter below is part of the signed catalog format. `kimquy catalog create --coding --block-size --healing-threshold --audits-per-day` sets `coding`, `coding.block_size`, `healing.threshold` and `audits.per_holder_per_day` for a catalog; a publish folder's `[[folder]]` table and a file's `.kimquy.toml` sidecar set the folder and file scopes ([publish folders](production.md#publish-folders)). A folder or file `healing.threshold` is carried by the file's record and must fit the file's coding; a catalog threshold outside the range of a file's own coding gives way to 90% of that file's shards.

| Publisher parameter | Scopes | Default |
| --- | --- | --- |
| `license` (`default_license` in a folder) | catalog, folder, file | none: files without a license stay pending |
| `coding.data`, `coding.parity` | catalog, folder, file | 10, 30 |
| `coding.block_size` (`auto`, or `"1 MiB"`, `"2 MiB"`, `"4 MiB"`, `"8 MiB"` or `"16 MiB"`; [shard size](storage.md#shard-size)) | catalog, folder, file | `auto`: by the length of each file |
| `healing.threshold` | catalog, folder, file | 36 (90% of the shards) |
| `placement.max_share_per_country`, `placement.max_share_per_network` | catalog | 25% |
| `audits.per_holder_per_day` | catalog | 20 |
| `compression.codec` (`auto`, `none`, `zstd`), `compression.level`, `compression.min_saving` | catalog, folder, file | `auto`, 19, 10% |
| `bittorrent.create_torrent` | catalog, folder, file | on |
