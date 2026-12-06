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
stage="$root/dist/dmg-stage"
app="$stage/$app_name.app"

trap 'rm -rf "$stage"' EXIT

# 1. release 빌드 (버전 동기화 포함, dist/macos/cash-flow 생성)
MACOS_ARCH=host sh "$root/build-macos.sh"

# 버전은 동기화된 뒤에 읽어야 함
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
dmg="$root/dist/macos/cash-flow-$version-macos-$arch.dmg"

# 2. .app 번들 구성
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

# 3. ad-hoc 서명 (Apple Silicon에서 실행되려면 최소한 필요)
codesign --force --deep --sign - "$app"

# 4. DMG 생성 (Applications 바로가기 포함)
ln -s /Applications "$stage/Applications"
mkdir -p "$root/dist/macos"
rm -f "$dmg"
hdiutil create -volname "$app_name" -srcfolder "$stage" -ov -format UDZO "$dmg"

echo "Created $dmg"
