#!/bin/sh
# Starts one machine of the test network: delays what it sends by DELAY_MS,
# captures its traffic to CAPTURE when set, then runs the given program.
set -eu
tc qdisc add dev eth0 root netem delay "${DELAY_MS:-0}ms"
if [ -n "${CAPTURE:-}" ]; then
  tcpdump -i eth0 -n -U -s 96 -w "$CAPTURE" 2>/dev/null &
  # The capture runs before the first packet of the program.
  until [ -s "$CAPTURE" ]; do sleep 0.05; done
fi
exec "$@"
