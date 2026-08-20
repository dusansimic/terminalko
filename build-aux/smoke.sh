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
# The config crate compiles the schemas; matching '*terminalko*' would also
# match a stale directory left by an older layout of the build scripts.
schema_dir="$root/$(find target/debug/build -type d -name schemas -path '*terminalko-config-*' | head -1)"
if [ ! -f "$schema_dir/gschemas.compiled" ]; then
  echo "FAIL: no compiled schemas at $schema_dir"
  exit 1
fi
config_dir="$(mktemp -d)"
# Every step here has to succeed even when there is nothing to do: under `set -e`
# a failed `kill` would abort the function, leave the temporary directory behind,
# and make the trap's status the script's — which looked like a test failure with
# every check passing.
cleanup() {
  if [ -n "${app:-}" ]; then
    kill "$app" 2>/dev/null || true
  fi
  if [ -n "${agent:-}" ]; then
    kill "$agent" 2>/dev/null || true
  fi
  rm -rf "$config_dir" || true
}
trap cleanup EXIT

export XDG_CONFIG_HOME="$config_dir"
export GSETTINGS_SCHEMA_DIR="$schema_dir"
# The window talks to a session agent. Give it a socket directory of its own so
# this test cannot reach — or leave sessions in — the real one. Note this is
# TK_RUNTIME_DIR and not XDG_RUNTIME_DIR: the Wayland socket lives in the latter,
# and a window that cannot find it cannot open a display.
export TK_RUNTIME_DIR="$config_dir/runtime"
mkdir -p "$TK_RUNTIME_DIR"
export TK_AGENT_PATH="$root/target/debug/terminalko-agent"
# The keyfile backend keeps settings in $XDG_CONFIG_HOME/glib-2.0/settings and
# needs no service, so writes are both isolated and observable. dconf would not
# be: its writes are proxied to a session service that has its own environment,
# and on a private bus GLib silently falls back to the in-memory backend, where
# a write is invisible to any other process.
export GSETTINGS_BACKEND=keyfile
# A private bus has no accessibility bus, and GTK warns when it cannot reach
# one, which G_DEBUG=fatal-warnings would turn into an abort.
export GTK_A11Y=none
# GDK's Vulkan renderer reports VK_SUBOPTIMAL_KHR as a warning while a surface is
# being resized — going fullscreen, for instance — and fatal-warnings turns that
# into an abort. This test is about warnings from Terminalko, not from a driver
# telling GTK its swapchain could be better, so it renders with cairo.
export GSK_RENDERER=cairo

bus=me.dusansimic.terminalko.Devel
failures=0

# Written before the application starts. The keyfile backend does not reliably
# report changes to a file that did not exist when the application read it, and
# a paste-guard that is still on would open a modal dialog that blocks the
# window from closing later in this script. The guard's logic is unit-tested.
gsettings set me.dusansimic.terminalko paste-guard false
gsettings set me.dusansimic.terminalko font-scale 1.0

idle="$config_dir/idle-shell.sh"
printf '#!/bin/sh\nsleep 20\n' > "$idle"
chmod +x "$idle"

# Start the agent explicitly with a short idle timeout, rather than letting the
# window start one that would outlive the test by five minutes.
SHELL="$idle" "$TK_AGENT_PATH" --idle-timeout 5 \
  >"$config_dir/agent-out" 2>"$config_dir/agent-err" &
agent=$!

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

# Dialogs are modal, so each one is closed again: one left open would block the
# window from closing at the end of this script.
close_dialog() {
  gdbus call --session --dest "$bus" --object-path "$window" \
    --method org.gtk.Actions.Activate "close-dialog" "[]" "{}" >/dev/null 2>&1 || true
  sleep 0.3
}

activate session-edit
close_dialog
echo "ok: session-edit"

activate session-find
echo "ok: session-find"

# Fullscreen twice, so the hover-reveal wiring is exercised both ways.
activate fullscreen
sleep 0.3
activate fullscreen
echo "ok: fullscreen"

# The shortcuts window is built in code, so a mistake there shows up here.
gdbus call --session --dest "$bus" --object-path /me/dusansimic/terminalko/Devel \
  --method org.gtk.Actions.Activate "shortcuts" "[]" "{}" >/dev/null
close_dialog
echo "ok: shortcuts"

# Opening the overview and closing it again: a broken template would fail here.
activate session-overview
sleep 0.3
activate session-overview
echo "ok: session-overview"

# Preferences is an application action rather than a window one.
gdbus call --session --dest "$bus" --object-path /me/dusansimic/terminalko/Devel \
  --method org.gtk.Actions.Activate "preferences" "[]" "{}" >/dev/null
close_dialog
echo "ok: preferences"

# --- the session tree ---------------------------------------------------------

schema=me.dusansimic.terminalko
session_schema=me.dusansimic.terminalko.session
folder_schema=me.dusansimic.terminalko.folder
tree=/me/dusansimic/terminalko

check() {
  if [ "$2" = "$3" ]; then
    echo "ok: $1"
  else
    echo "FAIL: $1 — got [$2], expected [$3]"
    failures=$((failures + 1))
  fi
}

session_key() {
  gsettings get "$session_schema:$tree/sessions/$1/" "$2"
}

# A first run must leave something usable behind, not an empty window.
first_run_count=$(gsettings get $schema sessions | tr ',' '\n' | grep -c "'" || true)
check "first run created a session" "$first_run_count" "1"

activate_with_string() {
  gdbus call --session --dest "$bus" --object-path "$window" \
    --method org.gtk.Actions.Activate "$1" "[<'$2'>]" "{}" >/dev/null
}

activate_with_string folder-new-named "Work"
folders=$(gsettings get $schema folders | tr -d "[]' " )
check "folder created" "$(printf '%s' "$folders" | grep -c '.')" "1"
folder_name=$(gsettings get "$folder_schema:$tree/folders/$folders/" name)
check "folder name stored" "$folder_name" "'Work'"

activate_with_string session-new-named "Smoke"
sleep 0.5

# The new session is the selected one; find it by name in the index.
smoke_id=""
for id in $(gsettings get $schema sessions | tr -d "[]'," ); do
  if [ "$(session_key "$id" name)" = "'Smoke'" ]; then
    smoke_id="$id"
  fi
done

if [ -z "$smoke_id" ]; then
  echo "FAIL: the created session is not in the index"
  failures=$((failures + 1))
else
  echo "ok: session created and indexed"

  activate_with_string session-colour "cyan"
  check "colour stored" "$(session_key "$smoke_id" colour)" "'cyan'"

  activate_with_string session-colour ""
  check "colour cleared" "$(session_key "$smoke_id" colour)" "''"

  # A session can be filed and unfiled. Without this the folder created above
  # can never hold anything, which is what made empty folders useless.
  folder_sessions() {
    # An empty list prints as `@as []`; drop the type so that empty is empty.
    gsettings get "$folder_schema:$tree/folders/$folders/" sessions |
      sed 's/^@as //' | tr -d "[]', "
  }

  activate_with_string session-move-to-folder "$folders"
  check "session moved into the folder" "$(folder_sessions)" "$smoke_id"

  activate_with_string session-move-to-folder ""
  check "session moved back out" "$(folder_sessions)" ""

  activate session-close
  echo "ok: session-close"
fi

# What the placeholder row of an empty folder does: create a session in that
# folder, without asking.
before=$(gsettings get $schema sessions | tr ',' '\n' | grep -c "'" || true)
activate_with_string folder-new-session "$folders"
sleep 0.5
after=$(gsettings get $schema sessions | tr ',' '\n' | grep -c "'" || true)
check "folder-new-session created a session" "$after" "$((before + 1))"
in_folder=$(gsettings get "$folder_schema:$tree/folders/$folders/" sessions | tr ',' '\n' | grep -c "'" || true)
check "folder-new-session filed it in the folder" "$in_folder" "1"

# What Ctrl+Shift+T activates: no argument, and no dialog. A dialog left open
# here would block the window from closing at the end of this script, so a
# regression shows up as a hang and an empty-stderr failure, not only as the
# checks below.
before=$(gsettings get $schema sessions | tr ',' '\n' | grep -c "'" || true)
activate session-new
sleep 0.5
after=$(gsettings get $schema sessions | tr ',' '\n' | grep -c "'" || true)
check "session-new created a session without asking" "$after" "$((before + 1))"

# The smoke shell reports no directory through OSC 7, so this exercises the
# fallback name rather than the inherited one — what matters here is that a
# session created without a dialog is still named.
unnamed=0
for id in $(gsettings get $schema sessions | tr -d "[]',"); do
  if [ "$(session_key "$id" name)" = "''" ]; then
    unnamed=$((unnamed + 1))
  fi
done
check "every session has a name" "$unnamed" "0"

# The paste guard reads the clipboard asynchronously; give it a moment to run.
sleep 1

if ! kill -0 $app 2>/dev/null; then
  echo "FAIL: application died while being driven"
  failures=$((failures + 1))
fi

sessions_before=$(gsettings get $schema sessions)

# Close through the action rather than a signal, so the window's close handler
# runs and saves what it is supposed to save.
activate close
wait $app 2>/dev/null || true

if [ -s "$config_dir/err" ]; then
  echo "FAIL: stderr was not empty:"
  cat "$config_dir/err"
  failures=$((failures + 1))
fi

last_selected=$(gsettings get $schema last-selected)
if [ "$last_selected" = "''" ]; then
  echo "FAIL: the selected session was not remembered"
  failures=$((failures + 1))
else
  echo "ok: selected session remembered"
fi

# --- restart: the tree must come back exactly as it was ----------------------

SHELL="$idle" G_DEBUG=fatal-warnings "$root/target/debug/terminalko" \
  >>"$config_dir/out" 2>"$config_dir/err2" &
app=$!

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
  echo "FAIL: the window did not come back after a restart"
  failures=$((failures + 1))
else
  check "the session tree survived a restart" "$(gsettings get $schema sessions)" "$sessions_before"
  # A second run must not invent another default session.
  check "no duplicate default session" "$(gsettings get $schema sessions)" "$sessions_before"

  if kill -0 "$agent" 2>/dev/null; then
    echo "ok: the agent outlived the window"
  else
    echo "FAIL: the agent died with the window"
    failures=$((failures + 1))
  fi
fi

if [ -S "$TK_RUNTIME_DIR/agent.sock" ]; then
  echo "ok: the agent is listening in its own runtime directory"
else
  echo "FAIL: no agent socket at $TK_RUNTIME_DIR/agent.sock"
  failures=$((failures + 1))
fi

kill $app 2>/dev/null || true
wait $app 2>/dev/null || true

if [ -s "$config_dir/err2" ]; then
  echo "FAIL: stderr was not empty on the second run:"
  cat "$config_dir/err2"
  failures=$((failures + 1))
fi

if [ "$failures" -ne 0 ]; then
  echo "smoke: $failures failure(s)"
  exit 1
fi

echo "smoke: OK"
exit 0
