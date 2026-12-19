#!/usr/bin/env bash
# Builds the Debian package, the RPM package and the systemd-sysext image for one
# Linux release binary. Needs nfpm and mksquashfs on PATH, and the web interface
# that `npm run build` in app/ builds.
#
# Usage: scripts/release/linux-packages.sh <binary> <arch> <version> <output-dir>
#   arch: amd64 or arm64
set -euo pipefail
if [[ $# -ne 4 ]]; then
  echo "usage: $0 <binary> <arch> <version> <output-dir>" >&2
  exit 2
fi
root="$(cd "$(dirname "$0")/../.." && pwd)"
binary="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
arch="$2"
version="${3#v}"
mkdir -p "$4"
output="$(cd "$4" && pwd)"

case "$arch" in
  amd64) deb_arch=amd64 rpm_arch=x86_64 sysext_arch=x86-64 ;;
  arm64) deb_arch=arm64 rpm_arch=aarch64 sysext_arch=arm64 ;;
  *)
    echo "unsupported architecture: $arch" >&2
    exit 2
    ;;
esac

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
cd "$root"

mkdir "$stage/package"
cp "$binary" "$stage/package/kimquy"
cp deploy/packages/{nfpm.yaml,kimquy.service,sysusers.conf,tmpfiles.conf,postinstall.sh,preremove.sh,postremove.sh} \
  config/kimquy.toml README.md LICENSE "$stage/package/"
cp -R app/dist "$stage/package/web"
export PACKAGE_ARCH="$arch" PACKAGE_VERSION="$version"
(
  cd "$stage/package"
  nfpm package --config nfpm.yaml --packager deb --target "$output/kimquy_${version}_${deb_arch}.deb"
  nfpm package --config nfpm.yaml --packager rpm --target "$output/kimquy-${version}-1.${rpm_arch}.rpm"
)

# A system extension holds only /usr. The release name in the image must match
# the installed image name, so the image is installed as kimquy.raw.
sysext="$stage/sysext"
install -D -m 0755 "$binary" "$sysext/usr/bin/kimquy"
install -D -m 0644 deploy/packages/kimquy.service "$sysext/usr/lib/systemd/system/kimquy.service"
install -D -m 0644 deploy/packages/sysusers.conf "$sysext/usr/lib/sysusers.d/kimquy.conf"
install -D -m 0644 deploy/packages/tmpfiles.conf "$sysext/usr/lib/tmpfiles.d/kimquy.conf"
install -D -m 0644 config/kimquy.toml "$sysext/usr/share/kimquy/kimquy.toml"
mkdir -p "$sysext/usr/share/kimquy"
cp -R app/dist "$sysext/usr/share/kimquy/web"
install -D -m 0644 LICENSE "$sysext/usr/share/doc/kimquy/LICENSE"
mkdir -p "$sysext/usr/lib/extension-release.d"
printf 'ID=_any\nARCHITECTURE=%s\n' "$sysext_arch" \
  > "$sysext/usr/lib/extension-release.d/extension-release.kimquy"
mksquashfs "$sysext" "$output/kimquy-sysext-linux-${arch}.raw" \
  -all-root -noappend -quiet -comp zstd

echo "Packaged:"
ls -1 "$output"/kimquy_"${version}"_"${deb_arch}".deb \
  "$output"/kimquy-"${version}"-1."${rpm_arch}".rpm \
  "$output"/kimquy-sysext-linux-"${arch}".raw
