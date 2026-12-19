#!/bin/sh
# Creates the service user, its home folder and its first configuration.
set -e
if command -v systemd-sysusers >/dev/null 2>&1; then
  systemd-sysusers kimquy.conf
fi
if command -v systemd-tmpfiles >/dev/null 2>&1; then
  systemd-tmpfiles --create kimquy.conf
fi
if command -v systemctl >/dev/null 2>&1; then
  systemctl daemon-reload >/dev/null 2>&1 || true
fi
