#!/usr/bin/env bash
# Checks an image as the Compose file runs it: not root, read-only, without
# capabilities. Two nodes meet over UDP, the second reads a file the first
# publishes, and both stop in order.
#
# Usage: scripts/test/container.sh [image]
set -euo pipefail
image="${1:-kimquy:local}"
name="kimquy-smoke-$$"
cleanup() {
  docker rm -f -v "$name-a" "$name-b" >/dev/null 2>&1 || true
  docker volume rm "$name-a" "$name-b" >/dev/null 2>&1 || true
  docker network rm "$name" >/dev/null 2>&1 || true
}
trap cleanup EXIT

start() {
  docker run -d --name "$1" --network "$name" --read-only --cap-drop ALL \
    --security-opt no-new-privileges:true --tmpfs /tmp:size=64m,noexec,nosuid \
    -v "$1:/data" "$image" run --interval 5 >/dev/null
}
invite() {
  for _ in $(seq 1 60); do
    found="$(docker logs "$1" 2>/dev/null | grep -o 'kimquy1:[A-Za-z0-9_-]*' | tail -n 1)"
    if [[ -n "$found" ]]; then
      echo "$found"
      return
    fi
    sleep 1
  done
  docker logs "$1" >&2
  return 1
}

docker network create "$name" >/dev/null
start "$name-a"
[[ "$(docker inspect --format '{{.Config.User}}' "$name-a")" == "10001:10001" ]]
seed="$(invite "$name-a")"
catalog="$(docker exec "$name-a" kimquy catalog create --name Smoke --contact takedown@example.org \
  --recovery-key-out /data/recovery.key)"
docker exec "$name-a" sh -c 'seq 1 20000 > /tmp/original.txt'
content="$(docker exec "$name-a" kimquy publish /tmp/original.txt --catalog "$catalog" --license CC0-1.0)"

# The first start of a volume writes the example configuration, which commands edit.
docker run --rm -v "$name-b:/data" "$image" catalog follow "$catalog" --quota "1 GiB" >/dev/null
docker run --rm -v "$name-b:/data" --entrypoint sh "$image" -c \
  "sed -i 's|^seeds = .*|seeds = [\"$seed\"]|' /data/kimquy.toml && grep -q '^bind = ' /data/kimquy.toml"
start "$name-b"
for attempt in $(seq 1 60); do
  if docker exec "$name-b" kimquy get "$content" --out /tmp/copy.txt >/dev/null 2>&1; then break; fi
  if [[ "$attempt" == 60 ]]; then docker logs "$name-b"; exit 1; fi
  sleep 1
done
[[ "$(docker exec "$name-b" cat /tmp/copy.txt | cksum)" == "$(seq 1 20000 | cksum)" ]]
for node in "$name-a" "$name-b"; do
  docker stop --time 45 "$node" >/dev/null
  [[ "$(docker inspect --format '{{.State.ExitCode}}' "$node")" == 0 ]]
done
echo "Two nodes met, a file was read across, and both stopped in order."
