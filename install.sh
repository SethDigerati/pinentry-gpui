#!/bin/sh
# install.sh - install the latest pinentry-gpui release.
#
#   curl -fsSL https://raw.githubusercontent.com/SethDigerati/pinentry-gpui/main/install.sh -o install.sh
#   sh install.sh
#
# Options (environment):
#   PREFIX                 install prefix (default: $HOME/.local)
#   PINENTRY_GPUI_VERSION  version to install (default: latest release)
#
# The release tarball is verified against the published sha256sums.txt.

set -eu

repo=SethDigerati/pinentry-gpui
prefix=${PREFIX:-$HOME/.local}
version=${PINENTRY_GPUI_VERSION:-}

arch=$(uname -m)
case "$arch" in
    x86_64|amd64) arch=x86_64 ;;
    aarch64|arm64) arch=aarch64 ;;
    *) echo "pinentry-gpui: unsupported architecture: $arch" >&2; exit 1 ;;
esac

if [ -z "$version" ]; then
    version=$(curl -fsSL "https://api.github.com/repos/$repo/releases/latest" |
        sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"v\([^"]*\)".*/\1/p' | head -n 1)
fi
if [ -z "$version" ]; then
    echo "pinentry-gpui: could not determine the latest version" >&2
    exit 1
fi

base="https://github.com/$repo/releases/download/v$version"
asset="pinentry-gpui-$version-$arch-linux.tar.gz"
tmp=$(mktemp -d "${TMPDIR:-/tmp}/pinentry-gpui.XXXXXX")
trap 'rm -rf "$tmp"' EXIT INT TERM

echo "downloading pinentry-gpui $version ($arch)"
curl -fsSL "$base/$asset" -o "$tmp/$asset"
curl -fsSL "$base/sha256sums.txt" -o "$tmp/sha256sums.txt"

expected=$(awk -v a="$asset" '$2 == a { print $1 }' "$tmp/sha256sums.txt")
if [ -z "$expected" ]; then
    echo "pinentry-gpui: no checksum for $asset in sha256sums.txt" >&2
    exit 1
fi
actual=$(sha256sum "$tmp/$asset" | awk '{ print $1 }')
if [ "$expected" != "$actual" ]; then
    echo "pinentry-gpui: checksum mismatch for $asset" >&2
    exit 1
fi

tar -xzf "$tmp/$asset" -C "$tmp"
src="$tmp/pinentry-gpui-$version-$arch-linux"
[ -d "$src" ] || src=$(find "$tmp" -maxdepth 1 -mindepth 1 -type d | head -n 1)

mkdir -p "$prefix"
if [ -d "$src/bin" ]; then
    cp -a "$src/." "$prefix/"
else
    # Older flat tarballs: single binary at the root.
    install -Dm755 "$src/pinentry-gpui" "$prefix/bin/pinentry-gpui"
fi

echo "installed pinentry-gpui $version to $prefix"
echo "point gpg-agent at it: pinentry-program $prefix/bin/pinentry-gpui"
