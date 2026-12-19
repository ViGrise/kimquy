#!/usr/bin/env bash
# Runs a static Linux release binary in an empty image, which has no C library,
# dynamic loader or other files, so any runtime library dependency fails the check.
#
# Usage: scripts/test/static-binary.sh <binary>
set -euo pipefail
if [[ $# -ne 1 ]]; then
  echo "usage: $0 <binary>" >&2
  exit 2
fi
image="kimquy-static-smoke-$$"
context="$(mktemp -d)"
cleanup() {
  docker image rm -f "$image" >/dev/null 2>&1 || true
  rm -rf "$context"
}
trap cleanup EXIT

cp "$1" "$context/kimquy"
printf 'FROM scratch\nCOPY kimquy /\n' | docker build -q -t "$image" -f - "$context" >/dev/null
docker run --rm "$image" /kimquy --version
docker run --rm --tmpfs /data -e KIMQUY_STORE=/data/store -e KIMQUY_CONFIG=/data/kimquy.toml "$image" \
  /kimquy catalog create --name Smoke --contact takedown@example.org --recovery-key-out /data/recovery.key
