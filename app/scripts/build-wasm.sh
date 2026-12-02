#!/bin/sh
# Builds the owner cryptography (crates/oxabl-cache-web-crypto) to WebAssembly and writes the
# bindings to app/resources/js/wasm/, which the owner worker imports. Run from anywhere in the
# nix shell.
set -eu
cd "$(dirname "$0")/.."
root=$(cd .. && pwd)
cargo build --manifest-path "$root/Cargo.toml" --locked --release \
  --target wasm32-unknown-unknown -p oxabl-cache-web-crypto
rm -rf resources/js/wasm
wasm-bindgen --target web --out-dir resources/js/wasm \
  "$root/target/wasm32-unknown-unknown/release/oxabl_cache_web_crypto.wasm"
