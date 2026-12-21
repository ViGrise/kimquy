#!/usr/bin/env bash
# Runs every check of the app: formatting, lint, types, tests and build of the
# web interface, then formatting, tests and lint of the desktop program, which
# embeds the built interface.
set -euo pipefail
cd "$(dirname "$0")/../app"
yarn install --frozen-lockfile
yarn verify
yarn test
yarn build
cd src-tauri
cargo fmt -- --check
cargo test --locked
cargo clippy --all-targets --locked -- -D warnings
