#!/bin/sh
# Adds the Rust standard library for wasm32-unknown-unknown to the toolchain of `rustc` on PATH
# when that toolchain lacks it. Laravel Cloud's Rust buildpack installs the channel of
# rust-toolchain.toml without rustup and without the toolchain file's targets.
# The archive is the official rust-std component of the pinned version. It is checked against
# the pinned SHA-256 before anything is unpacked. Update both with the channel in
# rust-toolchain.toml; the sha256 is in https://static.rust-lang.org/dist/<archive>.sha256.
# Usage: wasm-std.sh <cache directory>
set -eu

version=1.99.0
sha256=b760b0c9b08a6843c05de0098bd6802e23178ff473c4715ae57c1d679125bf22
target=wasm32-unknown-unknown

[ "$#" -eq 1 ] || { echo "usage: wasm-std.sh <cache directory>" >&2; exit 2; }
cache=$1
sysroot=$(rustc --print sysroot)

if [ -d "$sysroot/lib/rustlib/$target/lib" ]; then
  echo "wasm-std: $target is present in $sysroot"
  exit 0
fi

rustc_version=$(rustc --version | cut -d ' ' -f 2)
if [ "$rustc_version" != "$version" ]; then
  echo "wasm-std: rustc is $rustc_version, but deploy/cloud/wasm-std.sh pins rust-std $version; update its version and sha256" >&2
  exit 1
fi

name="rust-std-$version-$target"
archive="$cache/$name.tar.xz"
mkdir -p "$cache"
if [ ! -f "$archive" ]; then
  curl -sSfL --retry 3 -o "$archive.part" "https://static.rust-lang.org/dist/$name.tar.xz"
  mv "$archive.part" "$archive"
fi
if ! printf '%s  %s\n' "$sha256" "$archive" | sha256sum -c - >/dev/null 2>&1; then
  rm -f "$archive"
  echo "wasm-std: $name.tar.xz does not match the pinned SHA-256; removed it, nothing installed" >&2
  exit 1
fi

unpack="$cache/$name.unpack"
rm -rf "$unpack"
mkdir "$unpack"
tar -xJf "$archive" -C "$unpack"
cp -R "$unpack/$name/rust-std-$target/lib/rustlib/$target" "$sysroot/lib/rustlib/"
rm -rf "$unpack"

[ -d "$sysroot/lib/rustlib/$target/lib" ] || { echo "wasm-std: $target is still missing from $sysroot" >&2; exit 1; }
echo "wasm-std: installed rust-std $version for $target in $sysroot"
