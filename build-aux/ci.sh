#!/bin/sh
# Everything CI checks, runnable locally.
set -eu

cd "$(dirname "$0")/.."

echo "==> version check"
./build-aux/version-check.sh

echo "==> cargo fmt --check"
cargo fmt --all --check

echo "==> cargo clippy"
cargo clippy --workspace --all-targets -- -D warnings

# Before the tests: some of them spawn the agent and the command line as real
# processes, and cargo does not rebuild another crate's *binary* for a test.
echo "==> cargo build"
cargo build --workspace

echo "==> cargo test"
cargo test --workspace

echo "==> cargo build --release"
cargo build --workspace --release

echo "OK"
