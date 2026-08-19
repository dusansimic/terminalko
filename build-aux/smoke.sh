#!/bin/sh
# Local smoke test. Runs Terminalko in a private D-Bus session with a throwaway
# dconf, drives its window actions over org.gtk.Actions, and checks it exits
# cleanly with nothing on stderr under G_DEBUG=fatal-warnings.
#
# A private bus matters: dconf *writes* are proxied to the session's
# dconf-service, which uses its own environment. Overriding XDG_CONFIG_HOME for
# the client alone would leave reads isolated and writes landing in the real
# user database.
#
# Needs a display, so this is not part of ci.sh.
set -eu

if [ -z "${TK_SMOKE_INNER:-}" ]; then
  TK_SMOKE_INNER=1
  export TK_SMOKE_INNER
  exec dbus-run-session -- "$0" "$@"
fi

cd "$(dirname "$0")/.."
root="$PWD"

cargo build -q
schema_dir="$root/$(find target/debug/build -type d -name schemas -path '*terminalko*' | head -1)"
config_dir="$(mktemp -d)"
trap 'rm -rf "$config_dir"' EXIT

export XDG_CONFIG_HOME="$config_dir"
export GSETTINGS_SCHEMA_DIR="$schema_dir"
# The keyfile backend keeps settings in $XDG_CONFIG_HOME/glib-2.0/settings and
# needs no service, so writes are both isolated and observable. dconf would not
# be: its writes are proxied to a session service that has its own environment,
# and on a private bus GLib silently falls back to the in-memory backend, where
# a write is invisible to any other process.
export GSETTINGS_BACKEND=keyfile
# A private bus has no accessibility bus, and GTK warns when it cannot reach
# one, which G_DEBUG=fatal-warnings would turn into an abort.
export GTK_A11Y=none

bus=me.dusansimic.terminalko.Devel
failures=0

idle="$config_dir/idle-shell.sh"
printf '#!/bin/sh\nsleep 20\n' > "$idle"
chmod +x "$idle"

SHELL="$idle" G_DEBUG=fatal-warnings "$root/target/debug/terminalko" \
  >"$config_dir/out" 2>"$config_dir/err" &
app=$!

# Wait for the window to be exported on the bus.
window=""
i=0
while [ $i -lt 50 ]; do
  window=$(gdbus introspect --session --dest "$bus" \
    --object-path /me/dusansimic/terminalko/Devel/window --recurse 2>/dev/null |
    grep -oE "node /me/dusansimic/terminalko/Devel/window/[0-9]+" | head -1 | awk '{print $2}')
  [ -n "$window" ] && break
  i=$((i + 1))
  sleep 0.2
done

if [ -z "$window" ]; then
  echo "FAIL: window never appeared on the session bus"
  kill $app 2>/dev/null || true
  exit 1
fi
echo "window: $window"

activate() {
  gdbus call --session --dest "$bus" --object-path "$window" \
    --method org.gtk.Actions.Activate "$1" "[]" "{}" >/dev/null
}

# Doubles come back in full precision (1.1 reads as 1.1000000000000001), so
# compare numerically rather than as strings.
expect_scale() {
  actual=$(gsettings get me.dusansimic.terminalko font-scale)
  if awk -v a="$actual" -v b="$1" 'BEGIN { exit (a - b < 0.0001 && b - a < 0.0001) ? 0 : 1 }'; then
    echo "ok: font-scale $actual"
  else
    echo "FAIL: font-scale is $actual, expected $1"
    failures=$((failures + 1))
  fi
}

gsettings set me.dusansimic.terminalko font-scale 1.0
activate zoom-in
activate zoom-in
expect_scale 1.2
activate zoom-out
expect_scale 1.1
activate zoom-reset
expect_scale 1.0

for action in search search-next search-previous select-all copy paste; do
  activate "$action"
  echo "ok: $action"
done

# The paste guard reads the clipboard asynchronously; give it a moment to run.
sleep 1

if ! kill -0 $app 2>/dev/null; then
  echo "FAIL: application died while being driven"
  failures=$((failures + 1))
fi

kill $app 2>/dev/null || true
wait $app 2>/dev/null || true

if [ -s "$config_dir/err" ]; then
  echo "FAIL: stderr was not empty:"
  cat "$config_dir/err"
  failures=$((failures + 1))
fi

if [ "$failures" -ne 0 ]; then
  echo "smoke: $failures failure(s)"
  exit 1
fi

echo "smoke: OK"
