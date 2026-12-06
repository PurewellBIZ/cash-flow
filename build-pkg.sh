#!/bin/sh
set -eu

if [ "$(uname -s)" != "Darwin" ]; then
    echo "This script must be run on macOS." >&2
    exit 1
fi

root=$(CDPATH= cd "$(dirname "$0")" && pwd -P)
cd "$root"

app_name="Cash Flow"
bundle_id="biz.purewell.cashflow"
arch=$(uname -m)
stage="$root/dist/pkg-stage"
app="$stage/$app_name.app"

trap 'rm -rf "$stage"' EXIT

MACOS_ARCH=host sh "$root/build-macos.sh"

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
pkg="$root/dist/macos/cash-flow-$version-macos-$arch.pkg"

rm -rf "$stage"
mkdir -p "$stage"
cp -R "$root/dist/macos/$app_name.app" "$app"

# PKG 생성 (/Applications에 설치)
mkdir -p "$root/dist/macos"
rm -f "$pkg"
pkgbuild \
    --component "$app" \
    --install-location /Applications \
    --identifier "$bundle_id.pkg" \
    --version "$version" \
    "$pkg"

echo "Created $pkg"
