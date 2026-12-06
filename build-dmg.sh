#!/bin/sh
set -eu

if [ "$(uname -s)" != "Darwin" ]; then
    echo "This script must be run on macOS." >&2
    exit 1
fi

root=$(CDPATH= cd "$(dirname "$0")" && pwd -P)
cd "$root"

app_name="Cash Flow"
arch=$(uname -m)
stage="$root/dist/dmg-stage"
app="$stage/$app_name.app"

trap 'rm -rf "$stage"' EXIT

MACOS_ARCH=host sh "$root/build-macos.sh"

# 버전은 동기화된 뒤에 읽어야 함
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
dmg="$root/dist/macos/cash-flow-$version-macos-$arch.dmg"

rm -rf "$stage"
mkdir -p "$stage"
cp -R "$root/dist/macos/$app_name.app" "$app"

# DMG 생성 (Applications 바로가기 포함)
ln -s /Applications "$stage/Applications"
mkdir -p "$root/dist/macos"
rm -f "$dmg"
hdiutil create -volname "$app_name" -srcfolder "$stage" -ov -format UDZO "$dmg"

echo "Created $dmg"
