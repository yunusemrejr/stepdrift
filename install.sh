#!/bin/sh
# Installs stepdrift for the current user. Linux and macOS.
#   curl -fsSL https://raw.githubusercontent.com/yunusemrejr/stepdrift/main/install.sh | sh
# Set PREFIX to choose another folder (default: ~/.local/bin).
set -eu

tool=stepdrift
base="https://github.com/yunusemrejr/$tool/releases/latest/download"
dest="${PREFIX:-$HOME/.local/bin}"

fail() { echo "install: $1" >&2; exit 1; }

case "$(uname -s)" in
  Linux) os=linux ;;
  Darwin) os=macos ;;
  *) fail "unsupported system $(uname -s); on Windows use install.ps1" ;;
esac
# A translated macOS shell reports x86_64 on an Apple Silicon host.
cpu="$(uname -m)"
if [ "$os" = macos ] && [ "$(sysctl -in sysctl.proc_translated 2>/dev/null || true)" = 1 ]; then
  cpu=arm64
fi
case "${PLANTBENCH_ARCH:-$cpu}" in
  x86_64 | amd64 | x64) arch=x64 ;;
  aarch64 | arm64) arch=arm64 ;;
  armv8l | armv7l | armv7) arch=armv7 ;;
  *) fail "unsupported processor ${PLANTBENCH_ARCH:-$cpu}" ;;
esac
[ "$os" = macos ] && [ "$arch" = armv7 ] && fail "unsupported processor armv7 on macOS"

asset="$tool-$os-$arch.tar.gz"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT INT TERM

command -v curl >/dev/null 2>&1 || fail "curl is needed to download $tool. Install curl with your package manager and run this again."
echo "Downloading $asset"
curl -fsSL --proto '=https' --tlsv1.2 -o "$tmp/$asset" "$base/$asset" || fail "download failed: $base/$asset"
curl -fsSL --proto '=https' --tlsv1.2 -o "$tmp/SHA256SUMS" "$base/SHA256SUMS" || fail "download failed: $base/SHA256SUMS"

want="$(awk -v f="$asset" '$2 == f || $2 == "*" f { print $1 }' "$tmp/SHA256SUMS")"
[ -n "$want" ] || fail "no checksum listed for $asset"
if command -v sha256sum >/dev/null 2>&1; then
  got="$(sha256sum "$tmp/$asset" | awk '{ print $1 }')"
elif command -v shasum >/dev/null 2>&1; then
  got="$(shasum -a 256 "$tmp/$asset" | awk '{ print $1 }')"
elif command -v openssl >/dev/null 2>&1; then
  got="$(openssl dgst -sha256 "$tmp/$asset" | awk '{ print $NF }')"
else
  fail "install sha256sum, shasum or openssl to verify the download"
fi
[ "$want" = "$got" ] || fail "checksum mismatch for $asset (expected $want, got $got)"

mkdir "$tmp/x"
tar -xzf "$tmp/$asset" -C "$tmp/x" || fail "could not unpack $asset"
[ -f "$tmp/x/$tool" ] || fail "$asset does not contain $tool"
mkdir -p "$dest"
install -m 755 "$tmp/x/$tool" "$dest/$tool"

echo "Installed $dest/$tool"
case ":$PATH:" in
  *":$dest:"*) echo "Try it: $tool demo" ;;
  *) echo "Try it: $dest/$tool demo"
     echo "To type just '$tool' from now on, add this line to your shell profile (~/.profile, ~/.bashrc or ~/.zshrc):"
     echo "  export PATH=\"$dest:\$PATH\"" ;;
esac
