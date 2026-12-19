# Development

The workspace uses the stable Rust toolchain in `rust-toolchain.toml`, including Clippy and rustfmt. Compression links the bundled libzstd source through the `zstd` crate, so native builds need a C compiler. The `macfuse` feature (`cargo build -p kimquy-cli --features macfuse`) builds a program that mounts on macOS before 27; it needs macFUSE and `pkg-config`, and links the library of macFUSE, so it runs only where macFUSE is installed.

Run commands from the repository root.

1. Build with `scripts/build.sh` or `scripts/build.sh --release`.
2. Run `scripts/test.sh` for the complete default checks: formatting, Rust tests and Clippy with warnings denied.
3. Check dependency licenses, bans and sources with `cargo deny --locked --config .config/deny.toml check licenses sources bans`. `scripts/advisories.sh` checks that each RustSec advisory has a tracking issue.

## Test network

`scripts/testnet/run.py` runs a network on one machine with Docker: 20 nodes in five regions with delays between 5 and 120 ms, five of them relay-fronted, two relays, a machine that only reads, and a node that joins through a relay nobody else chose. Each is a container with its own address, on a network without a way out. The run publishes files and checks that every node holds its shards, that a reader gets every file byte for byte, that relay-fronted nodes send packets to their relays alone, that no file is lost when 30% of the nodes stop at once, the publisher among them, that the network heals, and that a tombstone removes a file everywhere. It takes about ten minutes after the first build of the image, and Docker needs 8 GB of memory. `--no-build` uses the image of the last run, `--keep` leaves the machines running, and `SEED` chooses which nodes stop.

## Releases

The workflow `.github/workflows/ci.yml` tests every change on Linux and macOS and builds both container images. A push to `main` also publishes the images under the tag `main`. A tag `v<version>` that equals `version` in `Cargo.toml` builds and publishes a release: images, binaries for Linux, macOS and Windows, Linux packages, Windows installers, a source archive with vendored dependencies, checksums and release notes. The label `release-build` on a pull request builds the macOS and Windows files and the source archive without publishing.

1. Set `version` in `Cargo.toml`, run `cargo check` to update `Cargo.lock`, and merge.
2. Tag the merge commit `v<version>` and push the tag.

`scripts/release/create-signing-key.sh` creates the key that signs release files and stores it as a secret of the repository; without it, releases carry checksums and no signatures. `scripts/test/smoke.sh`, `static-binary.sh` and `container.sh` check a built binary, a static binary and an image.

## Code organization

Each crate owns one layer of the [architecture](architecture.md#layers) and talks only to its neighbors. A module with child modules lives in its own directory with `mod.rs`; leaf child modules are files inside that directory, named for their responsibility. `lib.rs` and `mod.rs` hold the module doc, the module declarations and the re-exports that keep the public API stable. Unit tests sit next to the code: inline in a leaf file, or in `tests.rs` inside a module directory. Integration tests live in each crate's `tests/`. The `kimquy` binary has a thin `main.rs`, and `src/cli/` holds the arguments and one file per command. The source tree is in [architecture](architecture.md#source-organization). Formats that go on disk or on the wire have test vectors in `tests/vectors/`.

Behavior that an operator or publisher may change is a scoped option with a default. See [configuration](configuration.md).

Dependency audit policy lives in `.config/deny.toml`. Dependabot updates the pinned workflow actions weekly.

## Commits

Commit messages follow Conventional Commits, as in Rilgate:

- The subject is `type(scope): summary`, in lowercase and the imperative, such as `feat(store): rebuild the index from the store folder` or `fix(erasure): reject layouts with too few shard hashes`. Types are `feat`, `fix`, `perf`, `refactor`, `test`, `docs`, `ci`, `build` and `chore`; the scope is the crate without its `kimquy-` prefix, or an area such as `deps`, `design` or `release`.
- The body says what is true after the change and why, in short paragraphs wrapped at about 72 columns. Name settings, commands and files exactly.
- A breaking change adds `!` after the scope and a `BREAKING CHANGE:` paragraph that says what users must change.
- A pull request merged by squash keeps its number at the end of the subject, such as `(#12)`.

## Documentation

- Fold each change into the section that owns the topic. Do not append a paragraph, section or note for a new feature or fix. Rewrite the existing text so the page reads as if it was written once.
- One topic has one canonical section. Other pages keep one sentence and a link.
- Write what is true. Do not use "now", "no longer", "previously", "new" or version-specific wording. Commits and release notes hold the history; the design's decision log records why a rule changed.
- The configuration tables in [configuration](configuration.md) follow the order of the option groups. A new option goes into its group.
- When a change renames or removes a heading, update every link to its anchor.
