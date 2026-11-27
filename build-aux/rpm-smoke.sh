#!/bin/sh
# Smoke test for a *built package*. Extracts an rpm into a throwaway prefix and
# drives the binaries out of it, so a packaging mistake fails here: a schema left
# out of %files, a desktop entry that does not validate, an agent the window
# cannot find, the wrong application ID.
#
# build-aux/smoke.sh cannot see any of that — it drives target/debug, where every
# file is present whether or not the package ships it.
#
# Usage: build-aux/rpm-smoke.sh [path-to-rpm]
#        (default: the newest terminalko rpm under ~/rpmbuild/RPMS)
#
# Needs a display. Runs on a private D-Bus session, as smoke.sh does and for the
# same reason: dconf writes are proxied to a service with its own environment, so
# isolating the client alone would leave writes landing in the real user database.
set -eu

if [ -z "${TK_RPM_SMOKE_INNER:-}" ]; then
  TK_RPM_SMOKE_INNER=1
  export TK_RPM_SMOKE_INNER
  exec dbus-run-session -- "$0" "$@"
fi

rpm_file="${1:-}"
if [ -z "$rpm_file" ]; then
  rpm_file=$(find "$HOME/rpmbuild/RPMS" -name 'terminalko-[0-9]*.rpm' \
    ! -name '*debuginfo*' ! -name '*debugsource*' -printf '%T@ %p\n' 2>/dev/null |
    sort -rn | head -1 | cut -d' ' -f2-)
fi
if [ -z "$rpm_file" ] || [ ! -f "$rpm_file" ]; then
  echo "FAIL: no rpm to test (pass one as the first argument)"
  exit 1
fi
echo "testing $rpm_file"

work=$(mktemp -d)
failures=0
# Every step has to succeed even with nothing to do: under `set -e` a failed
# `kill` would make the trap's status the script's, which looks like a failure
# with every check passing.
cleanup() {
  if [ -n "${app:-}" ]; then kill "$app" 2>/dev/null || true; fi
  if [ -n "${agent:-}" ]; then kill "$agent" 2>/dev/null || true; fi
  rm -rf "$work" || true
}
trap cleanup EXIT

(cd "$work" && rpm2cpio "$rpm_file" | cpio -idm --quiet)
prefix="$work/usr"

for binary in terminalko terminalko-agent terminalkoctl; do
  if [ ! -x "$prefix/bin/$binary" ]; then
    echo "FAIL: the package has no $binary"
    exit 1
  fi
  if ldd "$prefix/bin/$binary" | grep -q 'not found'; then
    echo "FAIL: $binary has unresolved libraries:"
    ldd "$prefix/bin/$binary" | grep 'not found'
    failures=$((failures + 1))
  fi
done
echo "ok: three binaries, every library resolved"

# GLib treats a missing schema as fatal, so a schema left out of %files shows up
# the moment the window touches a session. Compiling here is what an installed
# package gets from its %post.
schema_dir="$prefix/share/glib-2.0/schemas"
for schema in me.dusansimic.terminalko me.dusansimic.terminalko.folder me.dusansimic.terminalko.session; do
  if [ ! -f "$schema_dir/$schema.gschema.xml" ]; then
    echo "FAIL: the package has no $schema schema"
    exit 1
  fi
done
glib-compile-schemas "$schema_dir"
echo "ok: three schemas, and they compile"

desktop_file="$prefix/share/applications/me.dusansimic.terminalko.desktop"
if [ ! -f "$desktop_file" ]; then
  echo "FAIL: the package has no desktop entry"
  exit 1
fi
desktop-file-validate "$desktop_file"
# Exec= has to name a program that exists once installed, and the icon has to be
# the one the package ships.
grep -q '^Exec=terminalko' "$desktop_file" || {
  echo "FAIL: the desktop entry does not run terminalko"
  failures=$((failures + 1))
}
icon=$(sed -n 's/^Icon=//p' "$desktop_file")
[ -f "$prefix/share/icons/hicolor/scalable/apps/$icon.svg" ] || {
  echo "FAIL: the desktop entry's icon $icon is not in the package"
  failures=$((failures + 1))
}
echo "ok: desktop entry valid, and it points at what the package ships"

for page in terminalko terminalko-agent terminalkoctl; do
  [ -f "$prefix/share/man/man1/$page.1" ] || [ -f "$prefix/share/man/man1/$page.1.gz" ] || {
    echo "FAIL: no man page for $page"
    failures=$((failures + 1))
  }
done
echo "ok: man pages present"

config_dir="$work/config"
mkdir -p "$config_dir"
export XDG_CONFIG_HOME="$config_dir"
export XDG_DATA_DIRS="$prefix/share:/usr/share"
export GSETTINGS_SCHEMA_DIR="$schema_dir"
# The keyfile backend needs no service, so writes are isolated and observable;
# dconf's are proxied to a service that would not see this environment.
export GSETTINGS_BACKEND=keyfile
# A runtime directory of its own, so this cannot reach — or leave sessions in —
# the real agent. Not XDG_RUNTIME_DIR: the Wayland socket lives there.
export TK_RUNTIME_DIR="$work/runtime"
mkdir -p "$TK_RUNTIME_DIR"
export TK_AGENT_PATH="$prefix/bin/terminalko-agent"
# A private bus has no accessibility bus and GTK warns when it cannot reach one,
# which fatal-warnings would turn into an abort. The Vulkan renderer reports
# VK_SUBOPTIMAL_KHR as a warning while a surface is resizing, for the same
# reason: this test is about warnings from Terminalko.
export GTK_A11Y=none
export GSK_RENDERER=cairo

# The installed application ID, without the .Devel a checkout build uses — hence
# the object path below. Getting this wrong is exactly the kind of packaging
# mistake this script exists to catch.
bus=me.dusansimic.terminalko

idle="$work/idle-shell.sh"
printf '#!/bin/sh\nsleep 20\n' > "$idle"
chmod +x "$idle"

# Written before the application starts: the keyfile backend does not reliably
# report a change to a file that did not exist when the application read it, and
# a paste guard still on would open a modal dialog that blocks the window from
# closing at the end.
gsettings set $bus paste-guard false

# Started explicitly with a short idle timeout, rather than letting the window
# start one that would outlive this script by five minutes.
SHELL="$idle" "$prefix/bin/terminalko-agent" --idle-timeout 5 \
  >"$work/agent-out" 2>"$work/agent-err" &
agent=$!

SHELL="$idle" G_DEBUG=fatal-warnings "$prefix/bin/terminalko" \
  >"$work/out" 2>"$work/err" &
app=$!

window=""
i=0
while [ $i -lt 60 ]; do
  window=$(gdbus introspect --session --dest "$bus" \
    --object-path /me/dusansimic/terminalko/window --recurse 2>/dev/null |
    grep -oE "node /me/dusansimic/terminalko/window/[0-9]+" | head -1 | awk '{print $2}')
  [ -n "$window" ] && break
  i=$((i + 1))
  sleep 0.2
done

if [ -z "$window" ]; then
  echo "FAIL: the packaged window never appeared on the session bus"
  cat "$work/err"
  exit 1
fi
echo "ok: the packaged window started ($window)"

activate() {
  gdbus call --session --dest "$bus" --object-path "$window" \
    --method org.gtk.Actions.Activate "$1" "[]" "{}" >/dev/null
}

# Enough to touch the session tree, the schemas and a template built from the
# resource bundle. The full action surface is smoke.sh's job.
activate zoom-in
activate zoom-reset
activate session-overview
sleep 0.3
activate session-overview
echo "ok: the packaged window took its actions"

# The first run has to leave a usable session behind, and the packaged command
# line has to reach the packaged agent and see it.
sleep 1
if ! "$prefix/bin/terminalkoctl" list > "$work/ctl-out" 2>&1; then
  echo "FAIL: terminalkoctl list failed:"
  cat "$work/ctl-out"
  failures=$((failures + 1))
elif ! grep -q attached "$work/ctl-out"; then
  echo "FAIL: terminalkoctl sees no attached session:"
  cat "$work/ctl-out"
  failures=$((failures + 1))
else
  echo "ok: the packaged terminalkoctl reached the packaged agent"
fi

# Through the action, so the window's close handler runs and saves what it saves.
activate close
wait $app 2>/dev/null || true
app=""

if [ -s "$work/err" ]; then
  echo "FAIL: stderr was not empty:"
  cat "$work/err"
  failures=$((failures + 1))
fi

if [ "$(gsettings get $bus last-selected)" = "''" ]; then
  echo "FAIL: the selected session was not remembered"
  failures=$((failures + 1))
else
  echo "ok: the session tree was written"
fi

if [ "$failures" -ne 0 ]; then
  echo "rpm smoke: $failures failure(s)"
  exit 1
fi

echo "rpm smoke: OK"
exit 0
