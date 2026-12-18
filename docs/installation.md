# Installation

Kimquy has no release yet. Build from source with the stable Rust toolchain in `rust-toolchain.toml`. Compression links the bundled libzstd source through the `zstd` crate, so native builds need a C compiler.

## Build from source

Run commands from the repository root:

```bash
scripts/build.sh
cargo run -p kimquy-cli -- --help
```

`scripts/build.sh --release` builds the optimized binary. The command is `kimquy`, built from the `kimquy-cli` crate into the target folder of cargo, for example `target/release/kimquy`. See [development](development.md) for the checks to run before you change code.

## Store folder and configuration file

The store folder holds everything the node keeps, and the configuration file holds its options.

| Location | Default | Set with |
| --- | --- | --- |
| Store folder | `~/Kimquy/store` | `--store <folder>` or `KIMQUY_STORE` |
| Configuration file | `~/Kimquy/kimquy.toml` | `--config <file>` or `KIMQUY_CONFIG` |

The home folder is `HOME`, or `USERPROFILE` when `HOME` is not set. A command-line option wins over the environment variable. When the configuration file does not exist, the node uses the built-in defaults. The layout of the store folder is in [storage](storage.md#store-folder), and the options are in [configuration](configuration.md).

## First run

Create a catalog, publish a file and run the node:

```bash
kimquy catalog create --name "My library" --contact takedown@example.org --recovery-key-out /media/usb/recovery.key
kimquy publish book.epub --catalog <catalog-id> --license CC-BY-4.0 --attribution "Jane Doe"
kimquy run
```

`kimquy run` prints the node's invite string. Another node joins through it with `network.seeds` ([bootstrap](network.md#bootstrap-without-a-server)). [Running a node](production.md) describes publishing, quotas and subscriptions, and monitoring.
