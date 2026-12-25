# Installation

Each release on [GitHub Releases](https://github.com/ViGrise/kimquy/releases) holds the files below. You can also [build from source](#build-from-source).

## Desktop app

The desktop app runs a node of its own and shows it in a window, or shows the node that already runs on the same store folder, or a node on another machine through its [web interface](production.md#web-interface). Closing the window keeps the node running, with an icon in the menu bar or tray; quitting from there stops it. A switch in the general settings has the app start as the person signs in, with its window closed. The app uses the same [store folder and configuration file](#store-folder-and-configuration-file) as the command line.

| System | Release file |
| --- | --- |
| macOS | `kimquy-desktop-darwin-arm64.dmg` (Apple silicon), `kimquy-desktop-darwin-amd64.dmg` (Intel) |
| Windows | `kimquy-desktop-windows-amd64.exe`, `kimquy-desktop-windows-arm64.exe` |
| Linux | `kimquy-desktop-linux-<arch>.deb`, `kimquy-desktop-linux-<arch>.rpm`, and `kimquy-desktop-linux-<arch>.AppImage`, which runs on most distributions without installing: make it executable with `chmod +x` and open it |

The app is not signed with a certificate of Apple or Microsoft. On macOS, open it once, then allow it under System Settings, Privacy & Security; on Windows, choose "More info" and "Run anyway".

A machine without a screen runs `kimquy` from the sections below, and shows the same pages in a browser through the [web interface](production.md#web-interface).

## Linux and macOS

```bash
curl -fsSL https://github.com/ViGrise/kimquy/releases/latest/download/install.sh | bash
```

The script downloads the release archive, checks it against `SHA256SUMS` and installs `kimquy` to `/usr/local/bin` and its web interface to `/usr/local/share/kimquy/web`, with `sudo` when the first folder is not writable. Run it again to upgrade. These variables change the defaults:

| Variable | Default | Description |
| --- | --- | --- |
| `INSTALL_DIR` | `/usr/local/bin` | Destination folder; the web interface goes to `../share/kimquy/web` from it |
| `VERSION` | `latest` | Release tag, for example `v0.1.0` |
| `LIBC` | detected | Linux only: `gnu` for the glibc build (glibc 2.36 or newer), `musl` for the static build |

## Linux packages

Each release has a Debian package, an RPM package and a systemd system extension image for amd64 and arm64. They hold the static build.

```bash
sudo apt install ./kimquy_<version>_amd64.deb
sudo dnf install ./kimquy-<version>-1.x86_64.rpm
```

The package creates the user `kimquy` with the home folder `/var/lib/kimquy`, writes a first configuration there as `kimquy/kimquy.toml`, and installs the `kimquy.service` unit. Edit the configuration, start the service, and run commands as that user, which finds the store and the configuration in their [default places](#store-folder-and-configuration-file):

```bash
sudo systemctl enable --now kimquy
sudo -u kimquy -H kimquy catalog list
```

Removing the package, also with a purge, keeps `/var/lib/kimquy`: it holds the node's key and may hold the only copy of what the node preserves.

The system extension image must be installed as `kimquy.raw`, the name its release file has:

```bash
sudo install -D -m 0644 kimquy-sysext-linux-amd64.raw /var/lib/extensions/kimquy.raw
sudo systemd-sysext refresh
sudo systemd-sysusers kimquy.conf
sudo systemd-tmpfiles --create kimquy.conf
sudo systemctl daemon-reload
sudo systemctl enable --now kimquy
```

## Windows

```powershell
irm https://github.com/ViGrise/kimquy/releases/latest/download/install.ps1 | iex
```

The script checks the download against `SHA256SUMS`, installs to `%LOCALAPPDATA%\kimquy\bin` and adds that folder to the user `PATH`. `VERSION` and `INSTALL_DIR` change the defaults. The release also has `kimquy-windows-amd64.msi` and `kimquy-windows-arm64.msi`, which install for every user. `kimquy mount` is not available on Windows.

## Docker

```bash
docker run -d --name kimquy --restart unless-stopped \
  -p 4433:4433/udp -v kimquy:/data ghcr.io/vigrise/kimquy:latest
docker exec kimquy kimquy catalog list
```

The volume `/data` holds the store, the node's key and the configuration `kimquy.toml`, which the first start writes. `latest` uses Alpine and `latest-debian` uses Debian. [Deployment examples](../deploy/README.md) has a Compose file.

## Verify a download

`SHA256SUMS` has the checksum of each release file whose name starts with `kimquy`:

```bash
sha256sum --check --ignore-missing SHA256SUMS
```

When the release has `.asc` files, each is the detached GPG signature of the file it is named after, made with the key in `kimquy-release-key.asc`.

## Build from source

Builds use the stable Rust toolchain in `rust-toolchain.toml`. Compression links the bundled libzstd source through the `zstd` crate, so native builds need a C compiler. Run commands from the repository root:

```bash
scripts/build.sh
cargo run -p kimquy-cli -- --help
```

`scripts/build.sh --release` builds the optimized binary. The command is `kimquy`, built from the `kimquy-cli` crate into the target folder of cargo, for example `target/release/kimquy`. `kimquy-src-vendor-<version>.tar.gz` of a release holds the source with every dependency and builds without a network: `scripts/build.sh --release --offline`. `yarn install` and `yarn build` in `app/` build the web interface into `app/dist`, the folder to name in `web.files`; this needs Node.js 22.12 or later. [Development](development.md) describes building the desktop app and the checks to run before you change code.

## Store folder and configuration file

The store folder holds everything the node keeps, and the configuration file holds its options.

| Location | Default | Set with |
| --- | --- | --- |
| Store folder | `~/kimquy/store` | `--store <folder>` or `KIMQUY_STORE` |
| Configuration file | `~/kimquy/kimquy.toml` | `--config <file>` or `KIMQUY_CONFIG` |

The home folder is `HOME`, or `USERPROFILE` when `HOME` is not set. A command-line option wins over the environment variable. When the configuration file does not exist, the node writes one that shows every option and sets none, so the built-in defaults hold. The layout of the store folder is in [storage](storage.md#store-folder), and the options are in [configuration](configuration.md).

## First run

Create a catalog, publish a file and run the node:

```bash
kimquy catalog create --name "My library" --contact takedown@example.org --recovery-key-out /media/usb/recovery.key
kimquy publish book.epub --catalog <catalog-id> --license CC-BY-4.0 --attribution "Jane Doe"
kimquy run
```

`kimquy run` logs the node's invite string on the terminal. Another node joins through it with `network.seeds` ([bootstrap](network.md#bootstrap-without-a-server)). [Running a node](production.md) describes publishing, quotas and subscriptions, the web interface and monitoring.
