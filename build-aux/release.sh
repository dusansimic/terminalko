#!/bin/sh
# Bumps the version everywhere it is written, adds a %changelog entry, and tags.
#
# Usage: build-aux/release.sh <version> [--tag]
#
# Without --tag it only edits the tree, so the changes can be read before
# anything is committed. build-aux/version-check.sh, which ci.sh runs, is what
# catches a bump done by hand and left half finished.
set -eu

cd "$(dirname "$0")/.."

version="${1:-}"
tag=no
if [ "${2:-}" = "--tag" ]; then
  tag=yes
fi

case "$version" in
  '' | -*)
    echo "usage: build-aux/release.sh <version> [--tag]"
    exit 2
    ;;
esac
if ! printf '%s' "$version" | grep -qE '^[0-9]+\.[0-9]+\.[0-9]+$'; then
  echo "release: '$version' is not a three-part version"
  exit 2
fi

if [ -n "$(git status --porcelain)" ]; then
  echo "release: the tree is dirty; commit or stash first"
  exit 1
fi

name=$(git config user.name)
email=$(git config user.email)
if [ -z "$name" ] || [ -z "$email" ]; then
  echo "release: set git user.name and user.email first"
  exit 1
fi
# rpm wants the C locale's day and month names regardless of the user's locale.
date=$(LC_ALL=C date '+%a %b %d %Y')

sed -i "s/^  version: '.*',$/  version: '$version',/" meson.build
sed -i "/^\[workspace\.package\]/,/^\[/s/^version = \".*\"$/version = \"$version\"/" Cargo.toml
sed -i "s/^Version:\([[:space:]]*\).*$/Version:\1$version/" build-aux/terminalko.spec
sed -i "s/^Release:\([[:space:]]*\).*$/Release:\11%{?dist}/" build-aux/terminalko.spec

# A new entry goes directly under %changelog, newest first.
awk -v v="$version" -v who="$name <$email>" -v d="$date" '
  { print }
  /^%changelog$/ && !done {
    printf "* %s %s - %s-1\n- Release %s\n\n", d, who, v, v
    done = 1
  }
' build-aux/terminalko.spec > build-aux/terminalko.spec.new
mv build-aux/terminalko.spec.new build-aux/terminalko.spec

# The workspace version lives in Cargo.lock too, for every member crate.
cargo update --workspace --offline >/dev/null 2>&1 || cargo update --workspace >/dev/null

./build-aux/version-check.sh

echo "release: edited meson.build, Cargo.toml, the spec and Cargo.lock"
if [ "$tag" = yes ]; then
  git add -A meson.build Cargo.toml Cargo.lock build-aux/terminalko.spec
  git commit -m "chore(release): $version"
  git tag -a "v$version" -m "Terminalko $version"
  echo "release: committed and tagged v$version"
else
  echo "release: review, then commit and tag v$version (or re-run with --tag)"
fi
