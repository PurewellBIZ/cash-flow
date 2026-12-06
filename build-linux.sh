#!/bin/sh
set -eu

if [ "$(uname -s)" != "Linux" ]; then
    echo "This script must be run on Linux." >&2
    exit 1
fi

root=$(CDPATH= cd "$(dirname "$0")" && pwd -P)
version=$(rustc -vV)
host=$(printf '%s\n' "$version" | sed -n 's/^host: //p')
case "$host" in
    *-unknown-linux-*) ;;
    *) echo "Rust host target is not Linux: $host" >&2; exit 1 ;;
esac

cd "$root"
sh "$root/sync-cargo-version.sh"
cargo build --release --bin cash-flow --no-default-features --target "$host" --target-dir "$root/target"
mkdir -p "$root/dist/linux"
cp "$root/target/$host/release/cash-flow" "$root/dist/linux/cash-flow"
cp "$root/LICENSE" "$root/dist/linux/"
cp "$root/THIRD_PARTY_NOTICES_LINUX.md" "$root/dist/linux/"
echo "Built and copied to $root/dist/linux"
