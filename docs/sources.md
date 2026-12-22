# External sources

Besides Kimquy holders, a node can fetch content from other networks and archives. Each kind of source is an adapter behind one contract, so a source is added without changing the rest of the design, and operators add their own as plugins. The plugin protocol is in the [specification](spec.md#6-source-plugins).

## Identifiers

A catalog record carries a `sources` list of `(scheme, identifier)` entries, for example `btih` with an infohash, `http` with a URL, or `ipfs` with a CID. The list is signed with the record, so a node trusts an identifier as far as it trusts the publisher. The scheme is an open string: a node keeps entries whose scheme it does not know and ignores them, so a new scheme needs no format change. Schemes outside the built-in set start with `x-`.

## Contract

An adapter answers two requests for an identifier: the length of the original file, and a byte range of it. It declares the schemes it reads, whether it supports ranges and whether it shows the node's address to a third party. Adapters return original bytes; Kimquy turns them into the stored stream: for an uncompressed file it reads only the group's range, otherwise it fetches the whole file, checks it against the ContentID and encodes it again with the encoder the layout names.

## Shared verification

Adapters are untrusted. Kimquy checks every range against the [layout record](storage.md#layout-record) (compressing first with the encoder the layout names, for a compressed file) and every whole file against the ContentID, and also against the source's own hash where the adapter provides one. An adapter that returns wrong data is downgraded locally like a bad holder.

## Uses

Kimquy holders always come first.

### Readers

A reader asks all holders at once and fetches the shards of a group, and several groups within `cache.read_ahead`, side by side. It falls back to sources when it cannot rebuild a group from Kimquy holders, or when they are too slow: when holders have not delivered a group within `sources.reader_wait` plus the time the group takes at `sources.reader_min_rate`, the reader reads the group from the file's sources, and goes on with holders if no source answers. It asks a holder that failed to send a shard once more before it gives up.

### Healing

When a group has fewer live shards than its data shard count, Kimquy alone cannot rebuild it; the healer fetches the group's range from a source, rebuilds the stored stream for that group, checks every shard against the layout record and places all its shards. If the shards do not match, because the healer's encoder differs, the healer keeps the file as a pin and the group shows as below target until the catalog publishes a new layout.

## Scope

Sources are used only for content listed in the catalogs the node subscribes to, and only for content its license rules let it hold. Tombstones and the local blocklist apply to them as to shards.

## Configuration

Each source has its own options ([configuration](configuration.md#sources)): enabled, fetch for readers, fetch for healing and a rate limit, set globally and overridable per catalog (enabling and the two uses also per file), and `sources.order` sets the order sources are tried in after Kimquy holders.

Relay-only mode rejects any source that shows the node's address ([relay-fronted storage nodes](network.md#relay-fronted-storage-nodes)). The HTTP source may be turned on in that mode when `sources.http.proxy` names a proxy, such as the SOCKS port of a Tor client the operator runs, which can itself use bridges: servers then see the proxy. The proxy must look up host names itself (`socks5h://` or `http://` with CONNECT), so the node's own resolver does not learn which archives it reads. A pluggable transport cannot carry sources by itself, because a bridge leads to one relay only.

## Built-in sources

| Source | Scheme | Ranges | Notes |
| --- | --- | --- | --- |
| BitTorrent | `btih` | yes | Off until enabled; the same client seeds, see below |
| HTTP(S) | `http` | yes, with Range requests | Original archives and mirrors such as Internet Archive, Project Gutenberg, Zenodo and Wikimedia Commons; BitTorrent web seeds |
| iroh-blobs | `iroh-blobs` | yes, with `bao` | The identifier is a blob ticket, which names a provider and the hash; the hash is the ContentID, and every range arrives with its `bao` proof. The node connects through its own Iroh endpoint, which shows its address to the provider |
| Offline import | none needed | not applicable | `kimquy import <dir>` reads a folder or drive without following links, hashes the files whose size matches a listed file, and keeps as whole files those that a catalog the node holds with a quota lists under a license it accepts. A layout record the node lacks is computed from the catalog's parameters and kept only when it matches the record's LayoutID, so import needs no network |

IPFS (through trustless HTTP gateways, whose CAR responses verify themselves) and Software Heritage (by SWHID, for source code catalogs) fit the same contract and are the next candidates.

## Plugins

An operator adds a source by installing a program and naming it in the configuration, as with pluggable transports. A plugin's name starts with `x-`, and the plugin is off until enabled, globally or per catalog:

```toml
[sources.x-example]
command = "/usr/local/bin/kimquy-source-example"
exposes_address = true
enabled = true
```

- The node starts the program when it starts and talks to it over standard input and output with one JSON message per line. The first exchange states the protocol version and the schemes the program handles. A range request names a file path that the program writes the bytes to, so binary data never passes through JSON. A program that exits or stalls is started again for the next request. The protocol is in the [specification](spec.md#6-source-plugins).
- Any language works, and the program needs no Kimquy code. Shared verification means a plugin cannot make the node accept wrong data; at worst it wastes time and bandwidth.
- A plugin runs with the permissions the operator gives it. Kimquy never downloads or installs plugins.
- `exposes_address` defaults to true, so relay-only mode rejects a plugin until the operator states that it does not show the node's address.

## BitTorrent

Kimquy nodes can be BitTorrent peers for the content they hold, which also puts Kimquy content in front of every BitTorrent client. Seeding is its own option, `bittorrent.seed` ([configuration](configuration.md#bittorrent)), off by default like fetching. One BitTorrent client per node reads `btih` sources and seeds, with one peer ID and one DHT node.

- **Torrent identifiers:** a catalog record may carry a `btih` source: the infohash in hexadecimal, followed by `/` and the file's path inside the torrent when the torrent holds more than one file; the file's offset follows from the torrent's metadata. The publisher's node creates a single-file torrent when it publishes a file, unless `bittorrent.create_torrent` is off, with the ContentID in hexadecimal as the name and pieces whose size follows from the layout record, so anyone with the file and its layout computes the same infohash ([specification](spec.md#torrents)), and lists it in the record. The node keeps the torrent file in `torrents/` in the store folder. A record may also point at a torrent that already exists, for example one an archive publishes. The infohash is signed with the record, so the piece hashes in the torrent's info dictionary are trusted as far as the publisher is.
- **Default:** the BitTorrent source and seeding are off until the operator enables them, because a swarm shows every peer's address ([running a node](production.md#external-sources-and-bittorrent)).
- **Scope:** the BitTorrent client of a node handles only infohashes listed in the catalogs the node subscribes to, and only for content its license rules let it hold. It never downloads or seeds any other torrent. It asks the peers in `bittorrent.peers` first and uses the Mainline DHT and the trackers in the torrent to find others. The client starts on the first `btih` read or the first torrent to seed; as a source it fetches the torrent's metadata, downloads only the pieces of the requested range, and removes the torrent and its pieces once the range is read. Tombstones and the local blocklist stop seeding in the next upkeep round. `bittorrent.upload_rate` and `bittorrent.download_rate` limit the client.
- **Seeding:** each upkeep round, a node with `bittorrent.seed` on for a catalog seeds the torrent of every whole file it keeps for it (a published file, a file in a publish folder, an imported or pinned file) whose record lists that torrent, and stops seeding files it no longer keeps or may not share. The client reads the file where it is and checks every piece against the torrent before it serves it; it never writes or deletes the node's files. The client accepts peers on `bittorrent.bind`.
- **Partial seeds:** for a file stored without compression, each data shard of a full group is exactly one piece of the torrent, so a node with `bittorrent.seed` on seeds the data shards it holds of a file it does not keep whole, and downloads none of the other pieces. Only someone with the whole file can compute its torrent, so a shard holder fetches the torrent from the swarm in the background and seeds from the next upkeep round; it needs a peer that has the torrent to be reachable once. It keeps the torrent in `torrents/swarm/`. A torrent with several files, another length or pieces of another size than the file's [shards](storage.md#shard-size) is left alone, since its pieces are not the file's shards. Shard holders of compressed files and parity holders seed nothing. A source read of a torrent the node seeds takes the torrent over, and seeding resumes in the next upkeep round.
- **Giving back:** a node that read a file from a swarm seeds it afterwards, also without `bittorrent.seed`, until it gave as many bytes as it took (`bittorrent.seed_ratio`) or a day passed (`bittorrent.seed_time`). It seeds the shards it [shares](replication.md#sharing-what-a-node-read), and where those are no pieces of the torrent, as for a compressed file or one smaller than a full group, it keeps a copy of the original for that time, within `sharing.cache`. It does this while `kimquy run` is running and `sharing.reads` is on.

The first implementation uses BitTorrent v1 single-file torrents. The pure-Rust library `librqbit` (Apache-2.0) supports v1, the Mainline DHT and rate limits; it does not list BitTorrent v2 support. v1 piece hashes use SHA-1, which is acceptable here because a forged piece would need a second preimage, and every file is checked against its ContentID in the end.
