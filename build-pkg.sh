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
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$root/dist/macos/cash-flow" "$app/Contents/MacOS/cash-flow"
cp "$root/dist/macos/LICENSE" "$root/dist/macos/THIRD_PARTY_NOTICES_MACOS.md" "$app/Contents/Resources/"

cat >"$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>$app_name</string>
    <key>CFBundleDisplayName</key><string>$app_name</string>
    <key>CFBundleIdentifier</key><string>$bundle_id</string>
    <key>CFBundleExecutable</key><string>cash-flow</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF

# ad-hoc 서명 (Apple Silicon 실행용 최소 서명)
codesign --force --deep --sign - "$app"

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
