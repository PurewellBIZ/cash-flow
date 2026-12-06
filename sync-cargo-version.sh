#!/bin/sh
set -eu

root=$(CDPATH= cd "$(dirname "$0")" && pwd -P)
cd "$root"
mkdir -p "$root/target"
rustc --edition=2021 "$root/scripts/sync-cargo-version.rs" -o "$root/target/sync-cargo-version"
exec "$root/target/sync-cargo-version"
