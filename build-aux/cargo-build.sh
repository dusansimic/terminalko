#!/bin/sh
# Builds Terminalko's binaries for meson.
# Invoked as: cargo-build.sh <output-directory> <profile> <binary>...
set -eu

output_dir="$1"
profile="$2"
shift 2
binaries="$*"

: "${CARGO_TARGET_DIR:?meson must set CARGO_TARGET_DIR}"
: "${TK_MANIFEST_PATH:?meson must set TK_MANIFEST_PATH}"

set -- --manifest-path "$TK_MANIFEST_PATH" --workspace
case "$profile" in
  development)
    built="$CARGO_TARGET_DIR/debug"
    ;;
  *)
    set -- "$@" --release
    built="$CARGO_TARGET_DIR/release"
    ;;
esac

# A packaged build has its crates vendored under vendor/ and no network to fall
# back on, so it must not even try to reach crates.io.
if [ "${TK_OFFLINE:-0}" = 1 ]; then
  set -- "$@" --offline
fi

cargo build "$@"

# Deliberately unquoted: the binary names were joined with spaces above and none
# of them contains one.
for binary in $binaries; do
  cp -f "$built/$binary" "$output_dir/$binary"
done
