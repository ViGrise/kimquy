<div align="center">

# Kimquy

**DATA PRESERVATION NETWORK**

[![CI](https://github.com/ViGrise/kimquy/actions/workflows/ci.yml/badge.svg)](https://github.com/ViGrise/kimquy/actions/workflows/ci.yml)
[![License: Apache 2.0](https://img.shields.io/badge/license-Apache_2.0-blue.svg)](LICENSE)
[![Rust: stable](https://img.shields.io/badge/Rust-stable-dea584.svg)](rust-toolchain.toml)
[![Status: early development](https://img.shields.io/badge/status-early_development-orange.svg)](#project-status)

Keep public knowledge alive on many independent machines, with no central server to lose.

[Documentation](#documentation) · [Specification](docs/spec.md) · [Development](docs/development.md) · [Issues](https://github.com/ViGrise/kimquy/issues) · [Contributing](#contributing)

</div>

## Why Kimquy

Knowledge disappears when the one place that holds it goes away: a server shuts down, a budget ends, a disk fails, a site is blocked. Kimquy spreads public-domain works, openly licensed material, open scientific data, public government documents and web archives over independent nodes that libraries, universities, archives and volunteers can run. No server, domain or company has to survive for the data to survive.

| Threat | What keeps the data |
| --- | --- |
| Nodes fail or leave | Files are encoded into groups of 40 pieces for different nodes, and any 10 pieces rebuild a group (the default, which publishers can change) |
| Losses add up over years | Nodes audit each other and rebuild lost pieces before too few are left |
| Data is damaged or forged | Every piece and every file is checked against hashes in signed catalogs |
| A publisher disappears | Catalogs and their files stay with the nodes that follow them |
| Access is blocked | Relays and pluggable transports can carry traffic where direct connections fail |

## Features

- **Durable storage:** files are compressed when that helps and encoded into redundant pieces. Data survives the loss of a large share of nodes at once, while each node holds only a small part of each file.
- **Self-healing:** nodes prove to each other that they still hold their pieces, and lost pieces are rebuilt elsewhere.
- **Verifiable content:** nothing a node sends has to be trusted, because everything is checked against signed hashes.
- **Signed catalogs with mandatory licenses:** every entry states its license, and directories of catalogs help people find them.
- **Opt-in replication:** a node holds only the catalogs its operator chose, within the space they gave. Publishers can withdraw files, and every operator can block content on their own node.
- **Copies spread as people read:** a node shares the files it reads, unless its operator turns that off, and gives back to BitTorrent swarms it reads from.
- **External sources:** nodes fill gaps from web archives, BitTorrent and iroh-blobs, and operators can add sources of their own.
- **Private local search:** queries run on your own machine over the catalogs you follow.
- **Desktop app and web interface:** the same pages show the health of your catalogs, search and publishing in a window, or in a browser on a machine without a screen.
- **Configurable:** options apply to the whole node, one catalog or one file, including a mode that keeps a node's address private.

## How it works

```mermaid
flowchart TD
    Publisher[Publisher] -->|signed catalog| Network[Kimquy network]
    Publisher -->|encoded file| Holders[Holder nodes]
    Network -->|who holds what| Holders
    Holders -->|audits and self-healing| Holders
    Reader[Reader] -->|enough pieces to rebuild| Holders
    Reader -->|missing pieces| Sources[External sources]
```

1. A publisher adds a file to a signed catalog, with its license and hash.
2. The file is encoded into pieces and spread over nodes that chose to follow the catalog.
3. Nodes check each other and rebuild lost pieces elsewhere.
4. A reader rebuilds the file from enough pieces, verifies every byte, and falls back to external sources when needed.

See the [architecture](docs/architecture.md) for the layers and crates, and the [specification](docs/spec.md) for the formats and protocols other implementations need.

## Installation

On Linux and macOS, the install script takes the latest release:

```bash
curl -fsSL https://github.com/ViGrise/kimquy/releases/latest/download/install.sh | bash
```

[Installation](docs/installation.md) also covers the desktop app, Windows, Linux packages, Docker images and building from source.

Publish a file and run a node (the store defaults to `~/kimquy/store`, the configuration to `~/kimquy/kimquy.toml`; see [store folder and configuration file](docs/installation.md#store-folder-and-configuration-file)):

```bash
kimquy catalog create --name "My library" --contact takedown@example.org --recovery-key-out /media/usb/recovery.key
kimquy publish book.epub --catalog <catalog-id> --license CC-BY-4.0 --attribution "Jane Doe"
kimquy run
```

`kimquy run` logs the node's invite string on the terminal; another node joins through it with `network.seeds`. [Running a node](docs/production.md) covers publishing, quotas, browsing and monitoring.

## Configuration

Options are set globally, per catalog or per file. Publisher parameters, such as coding and healing thresholds, are signed into catalogs. Each `[catalog."<id>"]` table subscribes the node to that catalog. `kimquy config show` prints the value in effect for each option and the scope that set it. See [configuration](docs/configuration.md).

```toml
[network]
seeds = ["kimquy1:..."]

[storage]
quota = "500 GiB"

[catalog."<catalog-id>"]
storage.quota = 0   # searchable and readable, nothing held
```

## Documentation

| Guide | What it covers |
| --- | --- |
| [Installation](docs/installation.md) | Desktop app, install scripts, packages, images, building from source, store folder and configuration file locations, first run |
| [Running a node](docs/production.md) | Publishing, relay-only operation, transports and bridges, IP data files, quotas, browsing, web interface and monitoring |
| [Configuration](docs/configuration.md) | Scopes, validation, operator options and publisher parameters |
| [Architecture](docs/architecture.md) | Layers, crates, dependency direction and runtime invariants |
| [Network](docs/network.md) | Identity, node roles, discovery, fetch protocol, bootstrap, wire layer, Sybil resistance |
| [Replication](docs/replication.md) | Subscriptions, placement, diversity limit, self-healing and audits |
| [Storage](docs/storage.md) | ContentID, compression, erasure coding, layout records and the store folder |
| [External sources](docs/sources.md) | Source contract, built-in sources, plugins and BitTorrent |
| [Catalogs](docs/catalogs.md) | Catalog structure, licensing, search, directories, removal and complaints |
| [Specification](docs/spec.md) | Formats and protocols, with normative test vectors |
| [Development](docs/development.md) | Build, tests, code organization and documentation rules |
| [Security policy](SECURITY.md) | Vulnerability reporting and scope |

## Project status

Kimquy is in early development. Content addressing, compression, erasure coding, the local store, signed catalogs, the local search index, the DHT, catalog sync, publishing, shard placement, audits, self-healing, external sources and pluggable transports (obfs4, Snowflake) work and are tested on local networks; obfs4 is tested with the real program and Snowflake with a stand-in, and nothing has run across countries yet.

## Contributing

[Bug reports](https://github.com/ViGrise/kimquy/issues), design feedback and [pull requests](https://github.com/ViGrise/kimquy/pulls) are welcome. Before you share configuration and logs, remove keys and secrets from them.

For code changes, read the [architecture](docs/architecture.md) first. Keep changes within the owning crate. Before you submit changes, run the default checks, and `scripts/test-app.sh` when you change `app/` or `crates/kimquy-api`:

```bash
scripts/test.sh
```

## License

Copyright 2026 [Thinh Hoang](https://www.thinhhv.com) and [ViGrise Technology](https://www.vigrise.com). Licensed under the [Apache License 2.0](LICENSE).
