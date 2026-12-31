#!/bin/sh
# Writes the Kotlin side of crates/halo-ffi into the folder given (made from
# the code each time, so not kept in git).
set -eu
cd "$(dirname "$0")/.."
out="${1:?Usage: scripts/kotlin-bindings.sh <folder>}"
cargo build --locked -p halo-ffi
cargo run --locked -q -p halo-ffi --features bindgen --bin uniffi-bindgen -- \
    generate --no-format --language kotlin --out-dir "$out" target/debug/libhalo_ffi.so
