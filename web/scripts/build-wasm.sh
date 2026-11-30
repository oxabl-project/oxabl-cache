#!/bin/sh
# Builds the owner cryptography (crates/oxabl-cache-web-crypto) to WebAssembly and writes the
# bindings to src/wasm/, which the worker imports. Run from web/ inside the nix shell.
set -eu
root=$(cd .. && pwd)
cargo build --manifest-path "$root/Cargo.toml" --locked --release \
  --target wasm32-unknown-unknown -p oxabl-cache-web-crypto
rm -rf src/wasm
wasm-bindgen --target web --out-dir src/wasm \
  "$root/target/wasm32-unknown-unknown/release/oxabl_cache_web_crypto.wasm"
