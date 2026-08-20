#!/bin/sh
# Runs the workspace tests for meson, so `meson test` — and therefore an rpm's
# %check — covers the Rust code and not only the data files.
#
# Invoked as: cargo-test.sh <profile>
set -eu

profile="$1"

: "${CARGO_TARGET_DIR:?meson must set CARGO_TARGET_DIR}"
: "${TK_MANIFEST_PATH:?meson must set TK_MANIFEST_PATH}"

# Same profile as cargo-build.sh, deliberately: the agent and command line tests
# spawn the *binaries* beside the test executable, and building the tests in the
# other profile would compile the whole dependency tree a second time and then
# look for binaries that are not there.
set -- --manifest-path "$TK_MANIFEST_PATH" --workspace
case "$profile" in
  development) ;;
  *) set -- "$@" --release ;;
esac

# A packaged build has its crates vendored and no network.
if [ "${TK_OFFLINE:-0}" = 1 ]; then
  set -- "$@" --offline
fi

exec cargo test "$@"
