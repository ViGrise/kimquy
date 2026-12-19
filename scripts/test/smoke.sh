#!/usr/bin/env bash
# Runs a release binary through publishing a file and reading it back from its
# store, without a network.
#
# Usage: scripts/test/smoke.sh <binary>
set -euo pipefail
if [[ $# -ne 1 ]]; then
  echo "usage: $0 <binary>" >&2
  exit 2
fi
binary="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cd "$work"
export KIMQUY_STORE=store KIMQUY_CONFIG=kimquy.toml

"$binary" --version
catalog="$("$binary" catalog create --name Smoke --contact takedown@example.org --recovery-key-out recovery.key | tr -d '\r')"
for n in $(seq 1 2000); do echo "line $n of a file that compresses"; done > original.txt
content="$("$binary" publish original.txt --catalog "$catalog" --license CC0-1.0 | tr -d '\r')"
"$binary" get "$content" --out copy.txt
cmp original.txt copy.txt
echo "The binary publishes a file and reads it back."
