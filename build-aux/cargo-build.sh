#!/bin/sh
# Builds Terminalko's binaries for meson.
# Invoked as: cargo-build.sh <output-directory> <profile> <binary>...
set -eu

output_dir="$1"
profile="$2"
shift 2

: "${CARGO_TARGET_DIR:?meson must set CARGO_TARGET_DIR}"
: "${TK_MANIFEST_PATH:?meson must set TK_MANIFEST_PATH}"

case "$profile" in
  development)
    cargo build --manifest-path "$TK_MANIFEST_PATH" --workspace
    built="$CARGO_TARGET_DIR/debug"
    ;;
  *)
    cargo build --manifest-path "$TK_MANIFEST_PATH" --workspace --release
    built="$CARGO_TARGET_DIR/release"
    ;;
esac

for binary in "$@"; do
  cp -f "$built/$binary" "$output_dir/$binary"
done
