#!/bin/sh
set -eu
cargo build --locked --release --lib --target wasm32-unknown-unknown
wasm-bindgen --target web --no-typescript --out-dir pkg "${CARGO_TARGET_DIR:-../../target}/wasm32-unknown-unknown/release/qubit_worker_example.wasm"
node --input-type=module <<'JS'
import { readFileSync, writeFileSync } from 'node:fs';
import { initSync, bindings } from './pkg/qubit_worker_example.js';
initSync({ module: readFileSync('./pkg/qubit_worker_example_bg.wasm') });
writeFileSync('bindings.ts', bindings());
JS
