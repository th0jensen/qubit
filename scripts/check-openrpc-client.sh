#!/usr/bin/env bash
set -euo pipefail
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

cargo run --locked --features openrpc --example openrpc > "$tmp/inventory.json"
npx --yes @open-rpc/generator@2.1.1 generate -t client -l rust \
  -d "$tmp/inventory.json" -o "$tmp/generated"

# Compile the untouched index.rs instead of the generator's empty lib.rs.
cp -R tests/openrpc-client/{Cargo.toml,Cargo.lock,src} "$tmp/"
target="${CARGO_TARGET_DIR:-$PWD/target}"
cargo build --locked --manifest-path "$tmp/Cargo.toml" --target-dir "$target"
INVENTORY_CLIENT="$target/debug/inventory-client" \
  cargo test --locked --features openrpc --example openrpc generated_client_calls_inventory -- --ignored
