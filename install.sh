#!/usr/bin/env bash
# Installs a Kimquy release binary and its web interface for Linux or macOS from
# GitHub Releases.
#
#   curl -fsSL https://github.com/ViGrise/kimquy/releases/latest/download/install.sh | bash
#
# VERSION selects a release tag (default: latest) and INSTALL_DIR the target
# directory (default: /usr/local/bin); the web interface goes to
# ../share/kimquy/web beside it. On Linux, LIBC selects the dynamic glibc
# build (gnu) or the static build (musl); by default the glibc build is used when
# the system has glibc 2.36 or newer. Archives are verified against SHA256SUMS.
set -euo pipefail

REPO="ViGrise/kimquy"
BIN_NAME="kimquy"
INSTALL_DIR="${INSTALL_DIR:-/usr/local/bin}"
VERSION="${VERSION:-latest}"

fail() {
  echo "$*" >&2
  exit 1
}

os="$(uname -s | tr '[:upper:]' '[:lower:]')"
case "$os" in
  linux | darwin) ;;
  *) fail "Unsupported OS: $os (on Windows, use install.ps1 from GitHub Releases)" ;;
esac

case "$(uname -m)" in
  x86_64 | amd64) arch="amd64" ;;
  aarch64 | arm64) arch="arm64" ;;
  *) fail "Unsupported architecture: $(uname -m)" ;;
esac

if [ "$VERSION" = "latest" ]; then
  base="https://github.com/${REPO}/releases/latest/download"
else
  base="https://github.com/${REPO}/releases/download/${VERSION}"
fi
variant=""
if [ "$os" = "linux" ]; then
  libc="${LIBC:-}"
  if [ -z "$libc" ]; then
    glibc="$(getconf GNU_LIBC_VERSION 2>/dev/null | awk '{print $2}' || true)"
    if [ -n "$glibc" ] && awk -v version="$glibc" 'BEGIN { split(version, part, "."); exit !(part[1] > 2 || (part[1] == 2 && part[2] >= 36)) }'; then
      libc="gnu"
    else
      libc="musl"
    fi
  fi
  case "$libc" in
    gnu) ;;
    musl) variant="-static" ;;
    *) fail "Unsupported LIBC: $libc (use gnu or musl)" ;;
  esac
fi
archive="${BIN_NAME}-${os}-${arch}${variant}.tar.gz"

download() {
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL "$1" -o "$2"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$2" "$1"
  else
    fail "curl or wget is required"
  fi
}

workdir="$(mktemp -d)"
trap 'rm -rf "$workdir"' EXIT

echo "Downloading ${archive} (${VERSION})..."
download "${base}/${archive}" "${workdir}/${archive}"
download "${base}/SHA256SUMS" "${workdir}/SHA256SUMS"

expected="$(awk -v file="$archive" '$2 == file {print $1}' "${workdir}/SHA256SUMS")"
[ -n "$expected" ] || fail "SHA256SUMS has no entry for ${archive}"
if command -v sha256sum >/dev/null 2>&1; then
  actual="$(sha256sum "${workdir}/${archive}" | awk '{print $1}')"
elif command -v shasum >/dev/null 2>&1; then
  actual="$(shasum -a 256 "${workdir}/${archive}" | awk '{print $1}')"
else
  actual="$(openssl dgst -sha256 -r "${workdir}/${archive}" | awk '{print $1}')"
fi
[ "$expected" = "$actual" ] || fail "Checksum mismatch for ${archive}"

tar -xzf "${workdir}/${archive}" -C "$workdir"
source="${workdir}/${BIN_NAME}-${os}-${arch}${variant}"

mkdir -p "$INSTALL_DIR" 2>/dev/null || true
if [ -w "$INSTALL_DIR" ]; then
  sudo=""
elif command -v sudo >/dev/null 2>&1; then
  sudo="sudo"
else
  fail "${INSTALL_DIR} is not writable; set INSTALL_DIR to a writable directory"
fi
$sudo mkdir -p "$INSTALL_DIR"
$sudo install -m 0755 "${source}/${BIN_NAME}" "${INSTALL_DIR}/${BIN_NAME}"
# The program looks for its web interface here, so nothing needs configuring.
share="$(dirname "$INSTALL_DIR")/share/kimquy"
if $sudo mkdir -p "$share" 2>/dev/null && $sudo rm -rf "${share}/web" && $sudo cp -R "${source}/web" "${share}/web"; then
  echo "Installed ${share}/web"
else
  echo "The web interface is not installed: ${share} is not writable" >&2
fi

echo "Installed ${INSTALL_DIR}/${BIN_NAME}"
if ! "${INSTALL_DIR}/${BIN_NAME}" --version; then
  if [ "$os" = "linux" ] && [ -z "$variant" ]; then
    fail "${BIN_NAME} is installed but cannot start; the glibc build needs glibc 2.36 or newer. Set LIBC=musl to install the static build."
  fi
  fail "${BIN_NAME} is installed but cannot start."
fi
