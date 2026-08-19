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
* **Drag-and-drop reordering is not implemented.** `AdwSidebar` exposes drop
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
