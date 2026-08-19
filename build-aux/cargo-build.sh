#!/bin/sh
# Builds the binary for meson. Invoked as: cargo-build.sh <output-path> <profile>
set -eu

output="$1"
profile="$2"

: "${CARGO_TARGET_DIR:?meson must set CARGO_TARGET_DIR}"
: "${TK_MANIFEST_PATH:?meson must set TK_MANIFEST_PATH}"

case "$profile" in
  development)
    cargo build --manifest-path "$TK_MANIFEST_PATH" --bin terminalko
    built="$CARGO_TARGET_DIR/debug/terminalko"
    ;;
  *)
    cargo build --manifest-path "$TK_MANIFEST_PATH" --release --bin terminalko
    built="$CARGO_TARGET_DIR/release/terminalko"
    ;;
esac

cp -f "$built" "$output"
