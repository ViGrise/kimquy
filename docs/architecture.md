# Workspace architecture

The workspace is split into crates that each own one layer or one part of a layer. Each layer talks only to its neighbors, so a layer can be swapped (for example Iroh instead of a custom Network + Wire) without touching the rest.

## Layers

| Layer | Contents |
| --- | --- |
| Application | CLI, desktop app, web interface, page for guests, optional web search gateway |
| Catalog and search | Signed records, mandatory license, tombstones, local Tantivy index |
| Replication | Catalog subscriptions, rendezvous placement, sampled audits, self-healing, diversity limits |
| Storage | BLAKE3 ContentID, optional zstd compression, layout records, Reed-Solomon 10+30, a store folder of plain files with a rebuildable index |
| Network | Iroh connections and relays, Kademlia DHT over Iroh, multi-source bootstrap, shard transfer, external sources (BitTorrent, HTTP, iroh-blobs, plugins) |
| Wire | Existing pluggable transports (obfs4, Snowflake); a custom Noise-based Wire only if those are blocked |

The pages for each layer are [catalogs](catalogs.md), [replication](replication.md), [storage](storage.md), [network](network.md) with the wire layer, and [external sources](sources.md).

## Crates

| Crate | Purpose | Main libraries |
| --- | --- | --- |
| `kimquy-content` | ContentID, compression, groups, deterministic CBOR, files replaced as a whole | `blake3`, `bao`, `zstd`, `zeekstd`, `ciborium` |
| `kimquy-erasure` | Shard encode and reconstruct, layout records | `reed-solomon-simd` |
| `kimquy-store` | Store folder: shards, packs, whole files, owners, rebuildable index | `redb` |
| `kimquy-catalog` | Records, signing, Merkle sync, tombstones | `aws-lc-rs`, `ed25519-dalek`, `ciborium` |
| `kimquy-search` | Local full-text index, metadata and content text | `tantivy` |
| `kimquy-net` | Iroh endpoints and relays, Kademlia DHT, shard transfer, the relay server (feature `relay`) | `iroh`, `iroh-relay` |
| `kimquy-sources` | Source contract, shared verification, HTTP, iroh-blobs, offline import, plugin host | `ureq`, `serde_json`, `iroh`, `iroh-blobs` |
| `kimquy-bittorrent` | BitTorrent source: fetching, then torrent creation and seeding | `librqbit` |
| `kimquy-wire` | Pluggable transport processes; custom Wire if needed | custom Wire: `snow`, `quinn`, `rustls` |
| `kimquy-replicate` | Placement, diversity limits, audits, self-healing | |
| `kimquy-node` / `kimquy-cli` | Daemon and command line | `tokio`, `clap`, `maxminddb` |
| `kimquy-api` | What the interfaces ask of a node, in process and over HTTP | `serde_json`, `axum`, `portable-pty` |
| `kimquy-telemetry` | Logs of the programs that run a node: the terminal and daily files | `tracing-subscriber`, `tracing-appender` |
| `kimquy-app` (in `app/`, outside the workspace) | Desktop app | `tauri` |

[Development](development.md#code-organization) holds the code organization rules.

## Dependency direction

```text
kimquy-app -> kimquy-api, kimquy-net, kimquy-node, kimquy-search, kimquy-telemetry
kimquy-cli -> kimquy-api, kimquy-telemetry, kimquy-node, kimquy-net, kimquy-wire, kimquy-catalog, kimquy-content, kimquy-erasure, kimquy-store, kimquy-search
kimquy-api -> kimquy-node, kimquy-catalog, kimquy-content, kimquy-search
kimquy-node -> kimquy-net, kimquy-replicate, kimquy-sources, kimquy-bittorrent, kimquy-wire, kimquy-search, kimquy-catalog, kimquy-store, kimquy-erasure, kimquy-content
kimquy-bittorrent -> kimquy-sources, kimquy-content
kimquy-sources -> kimquy-erasure, kimquy-content
kimquy-net -> kimquy-erasure, kimquy-content
kimquy-replicate -> kimquy-catalog, kimquy-erasure, kimquy-content
kimquy-search -> kimquy-catalog, kimquy-content
kimquy-catalog -> kimquy-erasure, kimquy-content
kimquy-store -> kimquy-erasure, kimquy-content
kimquy-erasure -> kimquy-content
kimquy-wire -> no Kimquy crate
kimquy-telemetry -> no Kimquy crate
kimquy-content -> no Kimquy crate
```

The arrows follow the crate manifests. `kimquy-content` does not depend on networking.

## Source organization

```text
crates/kimquy-content/src/      ContentID, compression and frames, groups, chunk proofs, deterministic CBOR, files replaced as a whole
crates/kimquy-erasure/src/      Coding parameters, group encoding, file encoding, layout records
crates/kimquy-store/src/store/  Store, index tables, shard sink, packs, whole files, reindex
crates/kimquy-catalog/src/
  header/                       Signed header; genesis, owner requests and resets
  tree/                         Merkle search tree: nodes, node stores, build, queries and proofs, sync
crates/kimquy-search/src/       Index schema, index updates, queries
crates/kimquy-net/src/          Network, peers, fetch and audit handlers, provider, stream framing, relay server
  dht/                          Kademlia: records, routing table, lookups, RPC, request handler
crates/kimquy-sources/src/      Source contract, shared verification, HTTP, iroh-blobs, plugins
crates/kimquy-bittorrent/src/   BitTorrent source and btih identifiers
crates/kimquy-wire/src/         Pluggable transport clients, SOCKS5, CONNECT proxy, bridges
crates/kimquy-replicate/src/    Placement, audits, standing, healing decisions
crates/kimquy-node/src/
  config/                       Option table, parsing, NodeConfig
  control/                      Control channel server and client, message codec
  node/                         Node: upkeep, reads, status, file transfers, IP locations, pacing
    replicate/                  Holders, peers, group rounds, audits
crates/kimquy-api/src/          Calls of the interfaces and of guests, their answers, HTTP servers
crates/kimquy-telemetry/src/    Log setup and daily files
crates/kimquy-cli/src/
  cli/                          Arguments and one file per command
app/src/                        Interface: pages, shared parts, API client
app/src-tauri/src/              Desktop app: embedded node, window, tray, commands
```

## Runtime invariants

No feature or option weakens these rules:

1. Every catalog record carries a license field. Values: an SPDX id (`CC-BY-4.0`, `CC0-1.0`, ...), `public-domain` with a basis, `LicenseRef-own-work`, or `unknown`. The field is never optional.
2. Nodes only replicate catalogs they explicitly subscribe to. Nothing is pushed onto a node it did not choose.
3. `unknown` and `LicenseRef-own-work` are not auto-replicated by other nodes unless the node operator opts in.
4. Tombstones and local blocklists are honored. A signed tombstone from a catalog's publisher removes shards on subscribed nodes; a node may refuse any ContentID locally.
5. Storage nodes are public by default. An operator may opt in to [relay-fronted mode](network.md#relay-fronted-storage-nodes), which hides the node's IP address behind public relays. A relay-fronted node follows rules 1-4 and 7 like any other node: no feature exempts a node from tombstones, blocklists, audits or license rules.
6. Kimquy invents no cryptography. It uses reviewed crates (`snow`, `ed25519-dalek`, `aws-lc-rs`, `blake3`, `rustls`) and published constructions. Anything in `kimquy-wire` needs an independent review before it is recommended to users.
7. Browsing the store is read-only. Content enters the network only through a publish folder or the publish API, signed and licensed.
