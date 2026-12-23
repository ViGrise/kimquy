# Deployment examples

Tagged releases publish binaries on GitHub Releases and images for Linux amd64 and arm64 at `ghcr.io/vigrise/kimquy`. [Installation](../docs/installation.md) describes each of them, and [running a node](../docs/production.md) what to configure.

## Docker Compose

```bash
docker compose -f deploy/docker/compose.yml up -d
docker compose -f deploy/docker/compose.yml exec kimquy kimquy catalog follow <catalog-id> --quota "100 GiB"
docker compose -f deploy/docker/compose.yml restart kimquy
```

`--build` builds the image from the source tree. The same image runs a [relay](../docs/production.md#running-a-relay) with the command `relay --listen <address> --url <URL>` in place of `run`, behind a reverse proxy with HTTPS. The container runs as user 10001 with a read-only filesystem and no capabilities; everything it writes is in the volume `/data`. To change options, edit `/data/kimquy.toml` in the volume and restart the container. Publish UDP port 4433 under the same number, since the node announces the port it listens on.

Docker's port forwarding may show the node its peers under an address of the Docker network. The node then bans misbehaving peers by key alone ([serving limits](../docs/production.md#serving-limits)); `network_mode: host` gives it their real addresses. `kimquy mount` needs `/dev/fuse` and the `SYS_ADMIN` capability, which the example does not give.

## systemd

The Debian and RPM packages and the system extension image install `deploy/packages/kimquy.service`. To use it with a release archive, put the binary at `/usr/bin/kimquy`, `sysusers.conf` at `/etc/sysusers.d/kimquy.conf`, `tmpfiles.conf` at `/etc/tmpfiles.d/kimquy.conf` and `config/kimquy.toml` at `/usr/share/kimquy/kimquy.toml`, then run `systemd-sysusers` and `systemd-tmpfiles --create`.

The service may write to `/var/lib/kimquy` alone, so commands that have the running node write a file, such as `kimquy get --out` and `kimquy catalog create --recovery-key-out`, take a path there. Give it other folders, such as a store on another disk, with `systemctl edit kimquy` and `ReadWritePaths=` or `BindPaths=`.
