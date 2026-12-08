#!/bin/sh
# Builds the app as Laravel Cloud's build command runs it (application root directory app/):
# the owner cryptography as WebAssembly, the frontend and the release binary. Cloud's Rust image
# has cargo, rustup, Node and npm, but neither pnpm nor wasm-bindgen-cli, which must be the exact
# version of the wasm-bindgen crate in Cargo.lock. A matching one on PATH (the nix shell's) is used
# as it is; otherwise it is built once into target/cloud-tools. The repository's other directories
# are present during a Cloud build, so the paths here are absolute from the repository root.
# Build command on Cloud: sh ../deploy/cloud/build-app.sh
set -eu

root=$(cd "$(dirname "$0")/../.." && pwd)
app="$root/app"

bindgen=$(sed -n '/^name = "wasm-bindgen"$/{n;s/^version = "\(.*\)"$/\1/p;}' "$root/Cargo.lock")
[ -n "$bindgen" ] || { echo "build-app: no wasm-bindgen in Cargo.lock" >&2; exit 1; }
if ! wasm-bindgen --version 2>/dev/null | grep -qx "wasm-bindgen $bindgen"; then
  tools="$root/target/cloud-tools/wasm-bindgen-$bindgen"
  if [ ! -x "$tools/bin/wasm-bindgen" ]; then
    (cd "$app" && cargo install --locked --root "$tools" wasm-bindgen-cli --version "$bindgen")
  fi
  PATH="$tools/bin:$PATH"
fi

# Cloud's buildpack installs the toolchain of rust-toolchain.toml without its targets, so rustup
# adds the WebAssembly target here. Without rustup (the nix shell), the toolchain must have it.
if command -v rustup >/dev/null 2>&1; then
  if ! (cd "$app" && rustup target list --installed) | grep -qx wasm32-unknown-unknown; then
    (cd "$app" && rustup target add wasm32-unknown-unknown)
  fi
fi

pnpm_version=$(sed -n 's/^ *"packageManager": "pnpm@\([^"]*\)".*/\1/p' "$app/package.json")
[ -n "$pnpm_version" ] || { echo "build-app: no pnpm version in app/package.json" >&2; exit 1; }
run_pnpm() {
  if [ "$(pnpm --version 2>/dev/null || true)" = "$pnpm_version" ]; then
    pnpm "$@"
  else
    npx --yes "pnpm@$pnpm_version" "$@"
  fi
}

cd "$app"
sh scripts/build-wasm.sh
run_pnpm install --frozen-lockfile
run_pnpm run build
cargo build --release --locked
echo "build-app: ok ($app/target/release/oxabl-cache-app)"
