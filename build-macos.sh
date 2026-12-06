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
for target in $targets; do
    if [ "${MACOS_ARCH-host}" = "host" ]; then
        output=cash-flow
    else
        case "$target" in
        x86_64-apple-darwin) output=cash-flow-x86_64 ;;
        aarch64-apple-darwin) output=cash-flow-arm64 ;;
        esac
    fi
    cp "$root/target/$target/release/cash-flow" "$root/dist/macos/$output"
done
cp "$root/LICENSE" "$root/dist/macos/"
cp "$root/THIRD_PARTY_NOTICES_MACOS.md" "$root/dist/macos/"
echo "Built and copied to $root/dist/macos"
