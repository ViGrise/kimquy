# Development

The workspace uses the stable Rust toolchain in `rust-toolchain.toml`, including Clippy and rustfmt. Compression links the bundled libzstd source through the `zstd` crate, so native builds need a C compiler.

Run commands from the repository root.

1. Build with `scripts/build.sh` or `scripts/build.sh --release`.
2. Run `scripts/test.sh` for the complete default checks: formatting, Rust tests and Clippy with warnings denied.
3. Check dependency licenses, bans and sources with `cargo deny --locked --config .config/deny.toml check licenses sources bans`. `scripts/advisories.sh` checks that each RustSec advisory has a tracking issue.

## Code organization

Each crate owns one layer of the [design](design.md#2-layered-architecture) and talks only to its neighbors. New modules live in their own directory with `mod.rs`; leaf child modules are files inside that directory. Unit tests sit next to the code, and integration tests live in each crate's `tests/`. Formats that go on disk or on the wire have test vectors in `tests/vectors/`.

Behavior that an operator or publisher may change is a scoped option with a default. See [configuration](design.md#configuration).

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
- The configuration tables in the design follow the order of the option groups. A new option goes into its group.
- When a change renames or removes a heading, update every link to its anchor.
