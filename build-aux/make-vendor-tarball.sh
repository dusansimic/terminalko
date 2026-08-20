#!/bin/sh
# Vendors every crate the workspace depends on into a second source tarball, so
# that %build never touches the network. A build that fetches from crates.io is
# not reproducible and is refused outright by koji and by a COPR chroot.
#
# Usage: build-aux/make-vendor-tarball.sh [output-directory]
#        (default: ~/rpmbuild/SOURCES)
set -eu

cd "$(dirname "$0")/.."

out="${1:-$HOME/rpmbuild/SOURCES}"
version=$(sed -n "s/^  version: '\(.*\)',$/\1/p" meson.build | head -1)
if [ -z "$version" ]; then
  echo "make-vendor-tarball: could not read the version from meson.build"
  exit 1
fi

mkdir -p "$out"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# --locked, so the tarball matches Cargo.lock exactly and a stale lock file is an
# error here rather than a surprise inside the rpm build.
cargo vendor --locked --manifest-path Cargo.toml "$work/vendor" >/dev/null

tarball="$out/terminalko-$version-vendor.tar.xz"
# Reproducible: fixed mtime, owner and sort order, so the same lock file gives
# the same bytes. --mtime takes the newest commit rather than the wall clock.
mtime=$(git log -1 --format=%cI 2>/dev/null || echo '@0')
tar caf "$tarball" \
  --sort=name \
  --mtime="$mtime" \
  --owner=0 --group=0 --numeric-owner \
  --mode='go-w' \
  -C "$work" vendor

echo "$tarball"
