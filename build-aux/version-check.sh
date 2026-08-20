#!/bin/sh
# The version is written in three places that have to agree: meson's project()
# (which names the dist tarball), the cargo workspace (which the binaries report
# through TK_VERSION), and the spec's Version (which names the rpm). Drift is
# quiet and nasty — an rpm named after one version carrying the binaries of
# another — so this fails the build instead of letting it through.
set -eu

cd "$(dirname "$0")/.."

meson_version=$(sed -n "s/^  version: '\(.*\)',$/\1/p" meson.build | head -1)
cargo_version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
spec_version=$(sed -n 's/^Version:[[:space:]]*\(.*\)$/\1/p' build-aux/terminalko.spec | head -1)

for pair in "meson.build:$meson_version" "Cargo.toml:$cargo_version" "spec:$spec_version"; do
  if [ -z "${pair#*:}" ]; then
    echo "version-check: could not read the version from ${pair%%:*}"
    exit 1
  fi
done

if [ "$meson_version" != "$cargo_version" ] || [ "$meson_version" != "$spec_version" ]; then
  echo "version-check: the version disagrees between files"
  echo "  meson.build  $meson_version"
  echo "  Cargo.toml   $cargo_version"
  echo "  spec         $spec_version"
  echo "Bump all three with build-aux/release.sh <version>."
  exit 1
fi

# The newest changelog entry has to name the version being packaged, or the rpm
# ships a changelog that stops short of itself.
if ! sed -n '/^%changelog/,$p' build-aux/terminalko.spec | sed -n '2p' |
  grep -q -- "- $spec_version-"; then
  echo "version-check: the newest %changelog entry is not for $spec_version"
  exit 1
fi

echo "version-check: $meson_version"
