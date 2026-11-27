#!/bin/sh
# Local smoke test. Runs Terminalko in a private D-Bus session with a throwaway
# dconf, drives its window actions over org.gtk.Actions, and checks it exits
# cleanly with nothing on stderr under G_DEBUG=fatal-warnings. It covers the
# persisted workspaces (first run, create, reorder, restart); removal asks for
# confirmation in the UI, so it is only opened and dismissed here.
#
# A private bus matters: dconf *writes* are proxied to the session's
# dconf-service, which uses its own environment. Overriding XDG_CONFIG_HOME for
# the client alone would leave reads isolated and writes landing in the real
# user database.
#
# Needs a display, so this is not part of ci.sh. Headless:
#   xvfb-run -a ./build-aux/smoke.sh
set -eu

if [ -z "${TK_SMOKE_INNER:-}" ]; then
  TK_SMOKE_INNER=1
  export TK_SMOKE_INNER
  exec dbus-run-session -- "$0" "$@"
fi

cd "$(dirname "$0")/.."
root="$PWD"

cargo build -q
# The config crate compiles the schemas into its OUT_DIR. Cargo keeps one build
# directory per feature/profile hash, so take the most recently built.
schema_dir=$(find target/debug/build -path '*terminalko-config*' -name gschemas.compiled \
  -printf '%T@ %h\n' | sort -n | tail -1 | cut -d' ' -f2-)
schema_dir="$root/$schema_dir"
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
  status=$?
  if [ "$status" -ne 0 ]; then
    # An abort under fatal-warnings lands here via a failed gdbus call; the
    # reason is in the application's stderr.
    for log in "$config_dir"/err "$config_dir"/err2; do
      if [ -s "$log" ]; then
        echo "--- $log"
        cat "$log"
      fi
    done
  fi
  if [ -n "${app:-}" ]; then
    kill "$app" 2>/dev/null || true
  fi
  rm -rf "$config_dir" || true
}
trap cleanup EXIT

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
# GDK's Vulkan renderer reports VK_SUBOPTIMAL_KHR as a warning while a surface is
# being resized — going fullscreen, for instance — and fatal-warnings turns that
# into an abort. This test is about warnings from Terminalko, not from a driver
# telling GTK its swapchain could be better, so it renders with cairo.
export GSK_RENDERER=cairo


bus=me.dusansimic.terminalko.Devel
failures=0
schema=me.dusansimic.terminalko
workspace_schema=me.dusansimic.terminalko.workspace
tree=/me/dusansimic/terminalko

# Written before the application starts. The keyfile backend does not reliably
# report changes to a file that did not exist when the application read it, and
# a paste-guard that is still on would open a modal dialog that blocks the
# window from closing later in this script. The guard's logic is unit-tested.
gsettings set $schema paste-guard false
gsettings set $schema font-scale 1.0

# A shell that is its own foreground process group, so no tab counts as busy
# and closing the window asks nothing. (A script that forked `sleep` would make
# the sleep the foreground group, and the tab would look busy.)
idle="$config_dir/idle-shell.sh"
printf '#!/bin/sh\nexec sleep 30\n' > "$idle"
chmod +x "$idle"

# Mesa reports a missing DRI3 under Xvfb as plain stderr lines. That is the
# display setup, not Terminalko, so those lines are not counted.
drop_mesa() {
  grep -v '^MESA' "$1" > "$1.filtered" 2>/dev/null || true
  mv "$1.filtered" "$1"
}

start_app() {
  SHELL="$idle" G_DEBUG=fatal-warnings "$root/target/debug/terminalko" \
    >>"$config_dir/out" 2>"$config_dir/$1" &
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
}

start_app err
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

activate_with() {
  gdbus call --session --dest "$bus" --object-path "$window" \
    --method org.gtk.Actions.Activate "$1" "[<$2>]" "{}" >/dev/null
}

check() {
  if [ "$2" = "$3" ]; then
    echo "ok: $1"
  else
    echo "FAIL: $1 - got [$2], expected [$3]"
    failures=$((failures + 1))
  fi
}

# Dialogs are modal, so each one is closed again: one left open would block the
# window from closing at the end of this script.
close_dialog() {
  gdbus call --session --dest "$bus" --object-path "$window" \
    --method org.gtk.Actions.Activate "close-dialog" "[]" "{}" >/dev/null 2>&1 || true
  sleep 0.3
}

# Doubles come back in full precision (1.1 reads as 1.1000000000000001), so
# compare numerically rather than as strings.
expect_scale() {
  actual=$(gsettings get $schema font-scale)
  if awk -v a="$actual" -v b="$1" 'BEGIN { exit (a - b < 0.0001 && b - a < 0.0001) ? 0 : 1 }'; then
    echo "ok: font-scale $actual"
  else
    echo "FAIL: font-scale is $actual, expected $1"
    failures=$((failures + 1))
  fi
}

# The ordered ids, space separated. An empty list prints as `@as []`.
ids() {
  gsettings get $schema workspaces | sed 's/^@as //' | tr -d "[]',"
}
count() {
  # shellcheck disable=SC2046
  set -- $(ids)
  echo $#
}
nth() {
  position=$1
  # shellcheck disable=SC2046
  set -- $(ids)
  shift $((position - 1))
  echo "$1"
}
ws_key() {
  gsettings get "$workspace_schema:$tree/workspaces/$1/" "$2"
}

# --- first run ----------------------------------------------------------------

check "first run created one workspace" "$(count)" "1"
home=$(nth 1)
check "the first workspace is Home" "$(ws_key "$home" name)" "'Home'"

# --- actions that do not touch the list -----------------------------------------

gsettings set $schema font-scale 1.0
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

# The shortcuts window is built in code, so a mistake there shows up here.
gdbus call --session --dest "$bus" --object-path /me/dusansimic/terminalko/Devel \
  --method org.gtk.Actions.Activate "shortcuts" "[]" "{}" >/dev/null
close_dialog
echo "ok: shortcuts"

# Preferences is an application action rather than a window one.
gdbus call --session --dest "$bus" --object-path /me/dusansimic/terminalko/Devel \
  --method org.gtk.Actions.Activate "preferences" "[]" "{}" >/dev/null
close_dialog
echo "ok: preferences"

# --- workspaces ---------------------------------------------------------------

activate_with workspace-create "('Alpha', 'first', '', 'cyan')"
activate_with workspace-create "('Beta', '', '', '')"
sleep 0.5
check "two workspaces were created" "$(count)" "3"
alpha=$(nth 2)
beta=$(nth 3)
check "created in order" "$(ws_key "$home" name) $(ws_key "$alpha" name) $(ws_key "$beta" name)" "'Home' 'Alpha' 'Beta'"
check "colour stored" "$(ws_key "$alpha" colour)" "'cyan'"
check "description stored" "$(ws_key "$alpha" description)" "'first'"

# The last created workspace is the one shown. A tab in it, and a second one.
activate_with workspace-new-tab "''"
sleep 0.5
activate_with workspace-new-tab "''"
sleep 0.5
echo "ok: workspace-new-tab"

activate_with workspace-select "'$home'"
activate workspace-next
activate workspace-previous
activate_with workspace-nth "int32 2"
echo "ok: workspace selection"

activate_with workspace-move-up "'$beta'"
sleep 0.3
check "move-up reordered" "$(ids)" "$home $beta $alpha"
activate_with workspace-move-down "'$beta'"
sleep 0.3
check "move-down reordered back" "$(ids)" "$home $alpha $beta"
activate_with workspace-move-up "'$beta'"
sleep 0.3
check "last workspace moved up" "$(ids)" "$home $beta $alpha"

# Removal is confirmed in the dialog, so it cannot finish over D-Bus: the dialog
# is opened and dismissed, and nothing may have been removed.
activate_with workspace-remove "'$alpha'"
sleep 0.5
close_dialog
check "dismissing the removal keeps every workspace" "$(count)" "3"

activate_with workspace-edit "''"
close_dialog
echo "ok: workspace-edit"
activate workspace-new
close_dialog
echo "ok: workspace-new"
check "dialogs created nothing" "$(count)" "3"

# Opening the overview and closing it again: a broken template would fail here.
activate_with workspace-select "'$home'"
activate_with workspace-new-tab "''"
sleep 0.5
# The waits matter: libadwaita fades thumbnails in on a timer, and closing the
# overview again straight away can leave the timer firing on a destroyed
# thumbnail (an Adwaita-CRITICAL, fatal here).
activate tab-overview
sleep 1
# The waits matter: libadwaita fades thumbnails in on a timer, and closing the
# overview again straight away can leave the timer firing on a destroyed
# thumbnail (an Adwaita-CRITICAL, fatal here).
activate tab-overview
sleep 1
echo "ok: tab-overview"

activate tab-close
sleep 0.3
echo "ok: tab-close"

activate toggle-sidebar
sleep 0.3
activate toggle-sidebar
echo "ok: toggle-sidebar"

# Fullscreen twice, so the hover-reveal wiring is exercised both ways.
activate fullscreen
sleep 0.3
activate fullscreen
echo "ok: fullscreen"

# The paste guard reads the clipboard asynchronously; give it a moment to run.
sleep 1

if ! kill -0 $app 2>/dev/null; then
  echo "FAIL: application died while being driven"
  failures=$((failures + 1))
fi

ids_before=$(ids)
names_before="$(ws_key "$home" name) $(ws_key "$beta" name) $(ws_key "$alpha" name)"

# Select a workspace that is not the last created, then close through the
# action rather than a signal so the window's close handler runs. Tabs are idle,
# so no confirmation is asked.
activate_with workspace-select "'$beta'"
sleep 0.3
gdbus call --session --dest "$bus" --object-path /me/dusansimic/terminalko/Devel \
  --method org.gtk.Actions.Activate "quit" "[]" "{}" >/dev/null
i=0
while kill -0 $app 2>/dev/null && [ $i -lt 50 ]; do
  i=$((i + 1))
  sleep 0.2
done
if kill -0 $app 2>/dev/null; then
  echo "FAIL: the window did not close (a dialog may be blocking it)"
  failures=$((failures + 1))
  kill $app 2>/dev/null || true
fi
wait $app 2>/dev/null || true

drop_mesa "$config_dir/err"
if [ -s "$config_dir/err" ]; then
  echo "FAIL: stderr was not empty:"
  cat "$config_dir/err"
  failures=$((failures + 1))
fi

check "last workspace remembered" "$(gsettings get $schema last-workspace)" "'$beta'"

# --- restart: the list must come back exactly as it was -----------------------

start_app err2
if [ -z "$window" ]; then
  echo "FAIL: the window did not come back after a restart"
  failures=$((failures + 1))
else
  check "the workspace list survived a restart" "$(ids)" "$ids_before"
  check "names survived a restart" "$(ws_key "$home" name) $(ws_key "$beta" name) $(ws_key "$alpha" name)" "$names_before"
  check "no duplicate default workspace" "$(count)" "3"
  check "last workspace still selected" "$(gsettings get $schema last-workspace)" "'$beta'"
fi

kill $app 2>/dev/null || true
wait $app 2>/dev/null || true

drop_mesa "$config_dir/err2"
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
