#!/usr/bin/env bash
# Builds the desktop app for the host and collects its installers as
# kimquy-desktop-<platform>.<ext>: dmg on macOS, exe on Windows, deb, rpm and
# AppImage on Linux. Needs Node.js, and on Linux the libraries in
# docs/development.md.
#
# Usage: scripts/release/desktop.sh <platform> <version> <output-dir>
set -euo pipefail
if [[ $# -ne 3 ]]; then
  echo "usage: $0 <platform> <version> <output-dir>" >&2
  exit 2
fi
root="$(cd "$(dirname "$0")/../.." && pwd)"
platform="$1"
version="${2#v}"
mkdir -p "$3"
output="$(cd "$3" && pwd)"
case "$platform" in
  darwin-*) bundles=(dmg) folders=(dmg) ;;
  windows-*) bundles=(nsis) folders=(nsis) ;;
  linux-*) bundles=(deb rpm appimage) folders=(deb rpm appimage) ;;
  *)
    echo "unsupported platform: $platform" >&2
    exit 2
    ;;
esac

cd "$root/app"
# The AppImage tools run as AppImages themselves, which needs no FUSE when they
# unpack first.
export APPIMAGE_EXTRACT_AND_RUN=1
yarn install --frozen-lockfile
target="$(cd src-tauri && cargo metadata --locked --no-deps --format-version 1 \
  | node -p 'JSON.parse(require("fs").readFileSync(0)).target_directory')"
# Git Bash on Windows reads paths in its own form.
command -v cygpath >/dev/null && target="$(cygpath -u "$target")"
bundle="$target/release/bundle"
rm -rf "$bundle"
# The workspace version is the one release version, so the app takes it here.
# Yarn takes the first "--" and the options before it for itself, so the
# program runs without it.
node_modules/.bin/tauri build --ci --bundles "$(IFS=,; echo "${bundles[*]}")" \
  --config "{\"version\":\"$version\"}" -- --locked
for folder in "${folders[@]}"; do
  ext="$folder"
  [[ "$folder" == nsis ]] && ext=exe
  [[ "$folder" == appimage ]] && ext=AppImage
  built=("$bundle/$folder/"*."$ext")
  [[ ${#built[@]} -eq 1 && -f "${built[0]}" ]] || { echo "no single $ext in $bundle/$folder" >&2; exit 1; }
  cp "${built[0]}" "$output/kimquy-desktop-$platform.$ext"
done
echo "Packaged:"
ls -1 "$output/kimquy-desktop-$platform".*
