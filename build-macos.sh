#!/bin/sh
set -eu

if [ "$(uname -s)" != "Darwin" ]; then
    echo "This script must be run on macOS." >&2
    exit 1
fi

root=$(CDPATH= cd "$(dirname "$0")" && pwd -P)
version=$(rustc -vV)
host=$(printf '%s\n' "$version" | sed -n 's/^host: //p')
case "$host" in
*-apple-darwin) ;;
*)
    echo "Rust host target is not macOS: $host" >&2
    exit 1
    ;;
esac

case "${MACOS_ARCH-host}" in
host)
    targets=$host
    ;;
x86|x86_64)
    targets=x86_64-apple-darwin
    ;;
arm64|aarch64)
    targets=aarch64-apple-darwin
    ;;
all)
    targets="x86_64-apple-darwin aarch64-apple-darwin"
    ;;
*)
    echo "Invalid MACOS_ARCH: ${MACOS_ARCH}. Use host, x86_64, arm64, or all." >&2
    exit 1
    ;;
esac

cd "$root"
sh "$root/sync-cargo-version.sh"
for target in $targets; do
    cargo build --release --bin cash-flow --no-default-features --target "$target" --target-dir "$root/target"
done

mkdir -p "$root/dist/macos"
stage=$(mktemp -d "$root/dist/macos/.cash-flow-build.XXXXXX")
trap 'rm -rf "$stage"' EXIT
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
for target in $targets; do
    if [ "${MACOS_ARCH-host}" = "host" ]; then
        output="Cash Flow.app"
    else
        case "$target" in
        x86_64-apple-darwin) output="Cash Flow-x86_64.app" ;;
        aarch64-apple-darwin) output="Cash Flow-arm64.app" ;;
        esac
    fi
    app="$stage/$output"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
    cp "$root/target/$target/release/cash-flow" "$app/Contents/MacOS/cash-flow"
    cp "$root/assets/icon.icns" "$app/Contents/Resources/icon.icns"
    cp "$root/LICENSE" "$root/THIRD_PARTY_NOTICES_MACOS.md" "$app/Contents/Resources/"
    cat >"$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Cash Flow</string>
    <key>CFBundleDisplayName</key><string>Cash Flow</string>
    <key>CFBundleIdentifier</key><string>biz.purewell.cashflow</string>
    <key>CFBundleExecutable</key><string>cash-flow</string>
    <key>CFBundleIconFile</key><string>icon.icns</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
    codesign --force --deep --sign - "$app"
done
for app in "$stage"/*.app; do
    output=$(basename "$app")
    rm -rf "$root/dist/macos/$output"
    mv "$app" "$root/dist/macos/$output"
done
cp "$root/LICENSE" "$root/dist/macos/"
cp "$root/THIRD_PARTY_NOTICES_MACOS.md" "$root/dist/macos/"
echo "Built and copied to $root/dist/macos"
