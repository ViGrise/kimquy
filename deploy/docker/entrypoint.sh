#!/bin/sh
# Gives a new volume the example configuration, then runs kimquy. Commands such
# as `kimquy catalog follow` edit the configuration, so it lives in the volume.
set -e
if [ ! -e "$KIMQUY_CONFIG" ]; then
  cp /usr/share/kimquy/kimquy.toml "$KIMQUY_CONFIG"
fi
exec kimquy "$@"
