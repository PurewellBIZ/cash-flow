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

cd "$root"
sh "$root/sync-cargo-version.sh"
cargo build --release --bin cash-flow --no-default-features --target "$host" --target-dir "$root/target"
mkdir -p "$root/dist/macos"
cp "$root/target/$host/release/cash-flow" "$root/dist/macos/cash-flow"
cp "$root/LICENSE" "$root/dist/macos/"
cp "$root/THIRD_PARTY_NOTICES_MACOS.md" "$root/dist/macos/"
echo "Built and copied to $root/dist/macos"
