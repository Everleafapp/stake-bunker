#!/usr/bin/env bash
# Build the bunker program into target/deploy/stake_bunker.so and print its SHA-256.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build-sbf --manifest-path programs/stake-bunker/Cargo.toml -- --locked
shasum -a 256 target/deploy/stake_bunker.so
