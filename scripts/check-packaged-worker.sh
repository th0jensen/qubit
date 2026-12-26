#!/usr/bin/env bash
# Exercise the release manifests, not the checkout's path dependency.
set -euo pipefail
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
git clone --quiet --local . "$tmp/release"
cd "$tmp/release"

# Version in isolation. Skip only the postversion lockfile/install hooks;
# keep the actual changesets, prerelease state, and dependency graph.
jq 'del(.pkgManagers[].postversion)' .changes/config.json > "$tmp/config.json"
mv "$tmp/config.json" .changes/config.json
npx --yes covector@0.13.2 version
cargo package --workspace --allow-dirty --no-verify --target-dir "$tmp/packages"

mkdir "$tmp/unpacked" "$tmp/consumer"
for archive in "$tmp"/packages/package/*.crate; do
  tar -xzf "$archive" -C "$tmp/unpacked"
done
qubit=("$tmp"/unpacked/qubit-[0-9]*)
macros=("$tmp"/unpacked/qubit-macros-*)
version=${macros[0]##*/qubit-macros-}
cargo metadata --manifest-path "${qubit[0]}/Cargo.toml" --no-deps --format-version 1 |
  jq -e --arg req "=$version" 'any(.packages[].dependencies[]; .name == "qubit-macros" and .path == null and .req == $req)'

cp -R examples/workers/{src,Cargo.lock} "$tmp/consumer/"
sed "s|path = \"[.][.]/[.][.]\"|path = \"${qubit[0]}\"|" examples/workers/Cargo.toml > "$tmp/consumer/Cargo.toml"
cd "$tmp/consumer"

# Published versions are immutable. Never mask a stale requirement with a
# path override to newer source bearing the same version. Only stand in for
# a macro release that does not exist yet, using its actual packaged files.
curl --fail --silent --show-error --retry 3 https://index.crates.io/qu/bi/qubit-macros -o "$tmp/index"
published=$(jq -s --arg v "$version" 'any(.[]; .vers == $v)' "$tmp/index")
if [[ $published == false ]]; then
  printf '\n[patch.crates-io]\nqubit-macros = { path = "%s" }\n' "${macros[0]}" >> Cargo.toml
fi
cargo build --lib --target wasm32-unknown-unknown
