#!/bin/sh
# The store and the node's key in /var/lib/kimquy stay, also after a purge: they
# may be the only copy of what the node preserves.
set -e
if command -v systemctl >/dev/null 2>&1; then
  systemctl daemon-reload >/dev/null 2>&1 || true
fi
