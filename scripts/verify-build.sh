#!/usr/bin/env bash
# Build the bunker twice in fresh target folders and compare the SHA-256 of the two .so files. Prints the toolchain so
# a run can be recorded in runs/. Same machine, same toolchain: this checks determinism, not cross-machine builds.
set -euo pipefail
cd "$(dirname "$0")/.."
A=$(mktemp -d)
B=$(mktemp -d)
trap 'rm -rf "$A" "$B"' EXIT
cargo build-sbf --version
for T in "$A" "$B"; do
  CARGO_TARGET_DIR="$T" cargo build-sbf --manifest-path programs/stake-bunker/Cargo.toml --sbf-out-dir "$T/deploy" -- --locked >/dev/null 2>&1
done
HA=$(shasum -a 256 "$A/deploy/stake_bunker.so" | cut -d' ' -f1)
HB=$(shasum -a 256 "$B/deploy/stake_bunker.so" | cut -d' ' -f1)
echo "build 1  $HA"
echo "build 2  $HB"
[ "$HA" = "$HB" ] && echo "identical" || { echo "DIFFERENT"; exit 1; }
