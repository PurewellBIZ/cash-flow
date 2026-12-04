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
    *) echo "Rust host target is not macOS: $host" >&2; exit 1 ;;
esac

cd "$root"
cargo build --release --bin cash-flow --no-default-features --target "$host" --target-dir "$root/target"
mkdir -p "$root/dist/macos"
cp "$root/target/$host/release/cash-flow" "$root/dist/macos/cash-flow"
echo "Built and copied to $root/dist/macos"
