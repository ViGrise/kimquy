<div align="center">

# Kimquy

[![CI](https://github.com/ViGrise/kimquy/actions/workflows/ci.yml/badge.svg)](https://github.com/ViGrise/kimquy/actions/workflows/ci.yml)
[![License: Apache 2.0](https://img.shields.io/badge/license-Apache_2.0-blue.svg)](LICENSE)
[![Rust: stable](https://img.shields.io/badge/Rust-stable-dea584.svg)](rust-toolchain.toml)
[![Status: design](https://img.shields.io/badge/status-design-orange.svg)](#project-status)

Kimquy is a decentralized network for preserving openly licensed and public-domain knowledge. Libraries, universities, archives and volunteers choose which catalogs they replicate.

[Design](docs/design.md) · [Specification](docs/spec.md) · [Development](docs/development.md) · [Issues](https://github.com/ViGrise/kimquy/issues) · [Contributing](#contributing)

</div>

## Features

- **Verifiable content:** every file and every piece of it is checked against signed hashes, so nodes need not be trusted.
- **Durable storage:** files are compressed when that helps and encoded into redundant pieces spread across independent nodes. Data survives the loss of a large share of nodes at once, while each node holds only a small part of each file.
- **Signed catalogs with mandatory licenses:** publishers describe their files in signed catalogs, and every entry states its license. Directories of catalogs help people find them.
- **Private local search:** search runs on your own machine over the catalogs you follow, and following a catalog to read it takes no storage beyond its metadata.
- **Opt-in replication:** nodes hold only the catalogs they choose, within the space they give. Nodes check each other, and lost pieces are rebuilt elsewhere.
- **Removal:** publishers can withdraw files from their catalogs, and every operator can block content on their own node.
- **External sources:** nodes can fill gaps from other networks and archives, and operators can add sources of their own.
- **Configurable:** every behavior is an option that can be set for the whole node, for one catalog or for one file, including a mode that keeps a node's address private.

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

See the [design](docs/design.md) for the full architecture and roadmap, and the [specification](docs/spec.md) for the formats and protocols other implementations need.

## Installation

Kimquy has no release yet. Build from source:

```bash
scripts/build.sh
cargo run -p kimquy-cli -- --help
```

Publish a file and run a node (the store defaults to `~/Kimquy/store`, the configuration to `~/Kimquy/kimquy.toml`):

```bash
kimquy catalog create --name "My library" --contact takedown@example.org --recovery-key-out /media/usb/recovery.key
kimquy publish book.epub --catalog <catalog-id> --license CC-BY-4.0 --attribution "Jane Doe"
kimquy run
```

`kimquy get <content-id> --out <file>` reads a file from the network and checks it. `kimquy import <folder>` takes the listed files from a folder or drive without the network. `kimquy catalog status <catalog>` shows the catalog's holders, where each is counted, and the files below their durability target. `kimquy run` prints the node's invite string; another node joins through it with `network.seeds`. Commands that change catalogs reach a running node through its control channel, or open the store themselves when no node runs.

## Configuration

Options are set globally, per catalog or per file. Publisher parameters, such as coding and healing thresholds, are signed into catalogs. Each `[catalog."<id>"]` table subscribes the node to that catalog. `kimquy config show` prints the value in effect for each option and the scope that set it. See [configuration](docs/design.md#configuration) in the design.

```toml
[network]
seeds = ["kimquy1:..."]

[storage]
quota = "500 GiB"

[catalog."<catalog-id>"]
storage.quota = 0   # searchable and readable, nothing held
```

## Documentation

| Guide | Contents |
| --- | --- |
| [Design](docs/design.md) | Goals, architecture, storage, replication, catalogs, configuration and roadmap |
| [Development](docs/development.md) | Build, tests, code organization and documentation rules |
| [Security policy](SECURITY.md) | Vulnerability reporting and scope |

## Project status

Kimquy is in early development. Content addressing, compression, erasure coding, the local store, signed catalogs, the local search index, the DHT, catalog sync, publishing, shard placement, audits, self-healing, external sources and pluggable transports (obfs4, Snowflake) work and are tested on local networks; the transports are tested with a stand-in, not yet with the real programs, and nothing has run across countries yet. See the [roadmap](docs/design.md#roadmap).

## Contributing

[Bug reports](https://github.com/ViGrise/kimquy/issues), design feedback and [pull requests](https://github.com/ViGrise/kimquy/pulls) are welcome. Before you share configuration and logs, remove keys and secrets from them.

For code changes, read the [design](docs/design.md) first. Keep changes within the owning crate. Before you submit changes, run the default checks:

```bash
scripts/test.sh
```

## License

Copyright 2026 [Thinh Hoang](https://www.thinhhv.com) and [ViGrise Technology](https://www.vigrise.com). Licensed under the [Apache License 2.0](LICENSE).
