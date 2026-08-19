# The session sidebar

## User-visible behaviour

A vertical list of sessions replaces the tab bar. Folders are section headings.
Each row shows the session's name, an icon for its type, and a dot that is
filled when the session is running and tinted with its accent colour.

Clicking a row opens that session, starting it if it is not running. Right-click
offers Open, Close, Rename…, Set Colour, Move Up, Move Down and Delete….

| Keys | |
|---|---|
| `Ctrl+Shift+T` | new session, in the selected session's folder |
| `Ctrl+Shift+D` | new folder |
| `Ctrl+1`…`Ctrl+9` | jump to a session by position |
| `Alt+Up` / `Alt+Down` | previous / next session |
| `F9` | show or hide the sidebar |
| `Ctrl+Shift+P` | find a session by name |
| `Ctrl+Shift+O` | show every open session at once |
| `F11` | fullscreen, with the header bar revealed at the top edge |
| `Ctrl+Shift+?` | keyboard shortcuts |

The window remembers which session was selected and reopens it next time.

## Mechanism

* `AdwOverlaySplitView` holds the sidebar and the content, with an
  `AdwBreakpoint` collapsing it below 700sp.
* `AdwSidebar` (libadwaita 1.9) provides the rows, sections, placeholder and
  per-row context menu. One level of folders is exactly what its flat sections
  model, which is why it fits.
* `AdwTabView` holds the terminals and **no `AdwTabBar` is ever added**. It
  still supplies page management, thumbnails and cross-window transfer; the
  sidebar is the only tab UI.
* Accents are named, never hex, and resolve through generated CSS so the same
  name can render differently in light and dark themes.

## The bell

A session that rings while you are looking elsewhere is marked: a bell beside its
row, and needs-attention on its page. Looking at it clears the mark.

A session that is both selected **and** in a focused window is not marked — you
were already there, and a mark you have to dismiss for something you just saw is
noise. Marking happens only when `visual-bell` is set; the sound is VTE's own.

## What a session is running

A row's subtitle says what the session is running now — `vim`, `cargo`, `sleep` —
and appends `· root` when that program is running as root, whatever the session's
type claims. A session running nothing recognisable falls back to its type, and a
plain local session shows no subtitle at all.

The agent works this out from the pty's **foreground process group**
(`tcgetpgrp`) rather than by walking the process tree: that is what the terminal
is actually talking to, it costs one syscall and three small `/proc` reads, and it
is right in the cases a tree walk gets wrong — a backgrounded job with a newer
child, for instance. It is looked up every two seconds and only broadcast when it
changes; a label that updates twice a second would be a distraction.

`terminalkoctl list` shows the same thing in its `RUNNING` column.

## Where a session is

The window's subtitle shows, in order of preference: the title the shell set,
else the working directory it reported through OSC 7 (with the home directory
shortened to `~`), else what it is running. A shell that reports none of these
leaves it empty rather than inventing something.

Reading OSC 7 uses `vte_terminal_get_current_directory_uri`, which VTE deprecated
in favour of termprops — but `vte.cwd` is a **URI** termprop and
`vte_terminal_ref_termprop_uri` is unbound in vte4 0.10. Reading it as a string
trips a `VTE-CRITICAL` assertion, so the deprecated accessor is the correct call
here until the bindings catch up.

## When a session ends

A session that ends while you are watching it says so in its own terminal, and
nothing else happens. One that ends while the window is unfocused, or while
another session is selected, raises a desktop notification naming the session and
its exit code. A session the agent is about to restart raises nothing — it will be
back.

Clicking the notification brings that session up — the only thing anyone wants
from it — preferring the window that already has it open, and opening a window if
the application has none left. Looking at the session takes the notification back,
so a tray does not keep offering something already dealt with.

Notifications are keyed by session, so one that fails repeatedly replaces its own
notification rather than stacking them up, and are skipped entirely when nothing
on the session bus can show them.

## Finding a session

`Ctrl+Shift+P` reveals a search entry above the sidebar and filters rows by name,
case-insensitively. `Escape` clears the filter and returns focus to the terminal.
The filter is `AdwSidebar`'s own, so it hides rows without disturbing the model
or the selection.

## Fullscreen

`F11` fullscreens the window and takes the header bar away with it: a terminal
using the whole screen should not spend part of it on a header. Moving the pointer
to within four pixels of the top edge brings it back, and it goes again once the
pointer is more than forty-eight pixels down — far enough that using the header
bar does not dismiss it. Leaving fullscreen always restores it, whatever the
pointer was doing.

## Seeing everything at once

`Ctrl+Shift+O`, or the button in the header bar, opens `AdwTabOverview`: a grid
of the sessions that are open in this window, with live thumbnails. New-tab is
switched off there, because sessions are created in the sidebar where they can be
put in a folder.

## Edge cases

* **The sidebar lists sessions, the tab view holds running ones.** The two are
  kept in step by a `syncing` flag, without which selecting in one would tell
  the other to select, which would tell the first again.
* **Rows are rebuilt, not updated.** `AdwSidebarItem` has no setters. With tens
  of sessions rebuilding is cheaper than the bookkeeping incremental updates
  would need, and it cannot drift from the model.
* **Selection survives a rebuild**: the selected session is found again by id,
  not by position.
* `AdwSidebarItem` carries no payload, so a row is mapped back to its session by
  finding its index in `AdwSidebar::items()`. That is why the window keeps an
  ordered list of session ids alongside the sidebar.
* A context menu command applies to the row it was opened on, not to the
  selection, which is what makes right-clicking a different row do the obvious
  thing.
* `Ctrl+9` with three sessions does nothing rather than complaining.
* **Drag-and-drop reordering is not implemented** — issue
  [#1](https://git.d4s4.xyz/dusan/terminalko/issues/1). `AdwSidebar` exposes drop
  signals but no per-row drag source, so dragging rows would mean replacing it
  with a hand-built `GtkListView`. Reordering is by menu for now; this is the
  one part of the sidebar plan not yet met.
* Sessions whose type is not `local` refuse to start with a message: their
  spawn strategies arrive with the session agent.

## Settings

`folders`, `scratch-sessions`, `sessions`, `last-selected`, `sidebar-visible`,
`sidebar-width`.

## References

* `AdwSidebar`: <https://gnome.pages.gitlab.gnome.org/libadwaita/doc/1-latest/class.Sidebar.html>
* `AdwOverlaySplitView`: <https://gnome.pages.gitlab.gnome.org/libadwaita/doc/1-latest/class.OverlaySplitView.html>
* `AdwTabView`: <https://gnome.pages.gitlab.gnome.org/libadwaita/doc/1-latest/class.TabView.html>
