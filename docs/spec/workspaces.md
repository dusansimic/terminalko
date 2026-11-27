# Workspaces and tabs

## User-visible behaviour

Terminalko is organised around **workspaces**. A workspace is a name, a
description, a default directory and a colour. It owns a set of terminal **tabs**.
Workspaces are remembered; tabs are not.

The window has one sidebar and one content area:

```text
┌────────────────────┬──────────────────────────────────────────┐
│ [＋▾]  Workspaces ☰│ [◧]   terminalko ~/…/crates   [▦] [⌕]    │
├────────────────────┼──────────────────────────────────────────┤
│▌terminalko         │ cargo build │ crates │ nvim               │
│▌GTK terminal …     ├──────────────────────────────────────────┤
│▌~/Projects/…/term… │ $ cargo build --workspace                │
│▌Thesis             │    Compiling terminalko v0.2.0           │
│▌LaTeX + data pipe… │     Finished dev profile                 │
│▌~/uni/thesis       │                                          │
│▌Home ●             │                                          │
│▌No description     │                                          │
│▌~                  │                                          │
└────────────────────┴──────────────────────────────────────────┘
```

* **Sidebar header.** The **＋** split button is at the start (top-left of the
  window), the title is *Workspaces*, and the main menu is at the end. Clicking
  **＋** opens the *New Workspace* dialog. Its **▾** half opens a menu with *New
  Workspace…* and *New Tab*, each showing its shortcut.
* **Workspace list.** One row per workspace, in the order the user arranged them.
* **Content header.** Sidebar toggle at the start; the window title (the
  workspace's name) and subtitle (the current tab's directory) in the middle; the
  tab overview button and the find button at the end.
* **Tab bar** under the header, for the selected workspace's tabs only.
* **Terminal** below it, with a stripe down its left edge in the workspace's
  colour.

Only plain local shells exist. Tabs are runtime-only: they die with the window and
nothing about them is saved. The window remembers its size, whether the sidebar is
shown, and which workspace was selected.

### A workspace row

Every row has the same three lines and a stripe, so the list has a constant row
height whatever is filled in.

| Part | Content | Style | When empty |
|---|---|---|---|
| Stripe | 4px bar down the left edge, full row height | the workspace's accent colour | never empty; an unknown colour name draws a neutral stripe, `currentColor` at 25% alpha |
| Line 1 | name, then the attention dot (hidden unless a tab rang) | heading, ellipsised at the end | *Untitled* |
| Line 2 | description | body, one line, ellipsised at the end | *No description*, dimmed and italic |
| Line 3 | default directory, `$HOME` shortened to `~` | caption, monospace, dimmed, ellipsised at the **start** | `~` |

The directory is ellipsised at the start because the end of a path is the part
that tells directories apart. The tooltip carries the full description and the
full directory.

### The row's context menu

Right-click, `Shift+F10` or the `Menu` key on a row opens: *New Tab*, *Workspace
Settings…*, *Move Up*, *Move Down* (insensitive on the last row; *Move Up* is
insensitive on the first) and *Remove Workspace…*.

### The workspace dialog

An `AdwDialog` with *Cancel* at the start, a title, and *Create* or *Save* at the
end. Fields: **Name** (required), **Description**, **Directory** (with a folder
picker button; empty means the home directory) and **Colour**, one of nine round
swatches. The same dialog serves both modes; *Settings…* opens it prefilled and
with *Save* in place of *Create*.

Colours are the nine named accents: red, orange, amber, green, teal, cyan, blue,
purple and pink. A colour is always set. A new workspace is given the least-used
accent so far, ties broken in that list's order, so the first nine workspaces are
all different.

## Behaviour

| Event | Result |
|---|---|
| First run (no workspaces) | Create *Home* with an empty directory and the blue accent, select it, open one tab. |
| Startup | Build the list, select the last-selected workspace (else the first), open one tab in it. The others stay tab-less until selected. |
| Select a workspace (click or keys) | Show its tab view; show its tab bar; point the tab overview and tab button at it. If it has no tabs and has not been opened this run, open one. Window title = its name; subtitle = the current tab's directory. |
| New tab | In the target workspace, the current one if none is named. Starts in the workspace's directory, or `$HOME` if that is empty or not a directory (a toast says *Directory not found, opened in home*). Selects the workspace and the new tab. |
| Shell exits | The tab closes, without a prompt. A workspace left with no tabs shows a *No Tabs* status page with a *New Tab* button. |
| Close tab (× or `Ctrl+Shift+W`) | Asks for confirmation, in an `AdwAlertDialog`, only if the tab is busy (see below). Cancelling changes nothing. |
| Close window | If any tab in any workspace is busy, one dialog says how many. Then saves the window size and last-selected workspace. |
| Create workspace | The dialog; on *Create*, writes the keys, appends the id, selects the workspace and opens one tab. |
| Edit workspace | The same dialog, prefilled; writes on *Save* only. Existing tabs keep the directory they started in; new tabs use the new one. The row and window title follow the change as it is made. |
| Move up / down | Swaps the workspace with its neighbour. At an end the action is disabled and its menu item insensitive. |
| Remove workspace | Always asks (*Remove* is destructive). The body says how many tabs will close, and whether any is busy. Then closes those tabs with no further prompts, drops the workspace's tab view and deletes its keys. Selects the next workspace, else the previous. With none left, shows a *No Workspaces* status page with a *New Workspace* button. |
| Bell in an unselected workspace | The tab is marked as needing attention and the row gets the attention dot. Looking at the workspace and the tab clears both. Gated on `visual-bell`. |
| Dialog validation | The name, trimmed, must not be empty; the directory must be empty or an existing directory (a leading `~` is expanded on save and the stored path is absolute). An invalid field gets the error style and the primary button becomes insensitive. |

A tab is **busy** when something other than its shell is in the foreground of its
terminal: `vim`, `cargo build`, `sleep 100`. A shell sitting at its prompt is not
busy. The check is one `tcgetpgrp(3)` call on the pty, comparing the foreground
process group with the shell's pid. It is a syscall rather than a walk of the
process tree because the foreground group is what the terminal is actually
talking to — a backgrounded job with a newer child does not count, and an error
(pty already gone) counts as not busy.

The removed things are removed on purpose: there is no session search, no
notification when a shell exits, no subtitle showing the foreground program, no
folders and no rename key. Tabs are cheap and short-lived, and a workspace is
renamed in its settings.

## Storage

Everything is in GSettings. There is no configuration file, and the GUI is the
only writer.

```text
/me/dusansimic/terminalko/                  workspaces=['UUID', …]  last-workspace='UUID'  (+ preferences)
/me/dusansimic/terminalko/workspaces/UUID/  name  description  cwd  colour
```

Workspaces use a **relocatable schema**, `me.dusansimic.terminalko.workspace`,
which has no path and is instantiated once per UUID. That gives per-key change
notification, `dconf-editor` browsability and free scriptability, and avoids
rewriting one large blob on every keystroke.

| Key | Type | Default | Meaning |
|---|---|---|---|
| `name` | `s` | `''` | Shown on line 1; empty displays as *Untitled* |
| `description` | `s` | `''` | Shown on line 2 |
| `cwd` | `s` | `''` | Directory new tabs start in; empty means the home directory |
| `colour` | `s` | `'blue'` | One of the nine accent names |

The application schema gains `workspaces` (`as`) and `last-workspace` (`s`).
`sidebar-visible`, which already exists, is bound to the sidebar's shown state.

* **The `workspaces` list is the only index and the order.** A workspace exists
  if its id is in the list. Nothing scans dconf for instances nobody listed, so
  there is nothing to tidy or adopt.
* **Write order keeps the list honest.** Creating writes the instance's keys and
  *then* appends the id. Deleting removes the id *first* and then resets every key
  of the instance. A crash in between leaves at most invisible defaults, never a
  visible row with nothing behind it.
* **No `flush`.** There is one process, so no other reader needs the values to
  have reached the daemon.
* **Tabs are not stored.** What was running is not recoverable by a terminal, and
  a tab list that reopened as empty shells would suggest otherwise.
* **No migration.** Keys from the earlier session model are ignored and the old
  schemas are gone. A first run creates *Home*.

## Mechanism

### Layout

* `AdwOverlaySplitView` holds the sidebar and the content, with an
  `AdwBreakpoint` collapsing it at 700sp and below. The sidebar takes a fifth or
  so of the width, capped at 320px.
* The sidebar is a `GtkListBox` with the `navigation-sidebar` style and single
  selection, bound to a `GListStore` of small items that carry only the
  workspace id. `AdwSidebar` was considered and rejected: it cannot draw a
  three-line row with a left stripe.
* The store is rebuilt when the `workspaces` key changes, which is cheap at tens
  of rows. Edits to a workspace's own keys never rebuild: each row watches its
  settings object and updates its labels and stripe in place, and disconnects
  that handler when it is disposed.
* The content is an `AdwTabOverview` around a toolbar view containing the header,
  a `GtkStack` of tab bars (one per workspace) and a `GtkStack` of views.
* **One `AdwTabView` per workspace**, kept in the stack under the workspace id and
  created when the workspace gets its first tab. A tab-less workspace shows a
  status page instead; so does an empty list.
* **One tab bar per workspace, one overview and one tab button, shared.** Each
  workspace's `AdwTabBar` (never auto-hiding) is bound once to its view and kept in
  a stack beside the view's, under the same id. Re-pointing a single bar at another
  view while pages come and go leaves it drawing stale tabs. Selecting a workspace
  shows its bar and view, and re-points the overview and the tab button only if
  they are not on that view already. A tab bar has a single view, so there is no
  way to drag a tab into another workspace's view, which is what is wanted. An
  open overview is closed before the switch, because swapping its view while it is
  showing is not something the widget promises to handle.
* The overview's new-tab button opens a tab in the current workspace.
* The split button is in the sidebar header, so it is hidden with the sidebar.
  `Ctrl+Shift+N` and `Ctrl+Shift+T` keep working then.
* Each tab view handles `close-page` (the busy confirmation), selected-page changes
  (title, subtitle, clearing the attention mark) and page removal (switching to
  the empty state).

### Context menu

A click gesture for button 3 on the list, plus a key controller for `Shift+F10`
and `Menu`, resolves the row under the pointer, builds a `GMenu` whose items carry
that workspace's id as their action target, and shows a `GtkPopoverMenu` parented
to the row. **The menu acts on the row it was opened on, never on the selection.**
That is what makes right-clicking a different row do the obvious thing, and no
handler reads the selection to decide what to act on. Move-up and move-down are
enabled according to whether that row can move.

### Spawning a shell

The GUI process spawns the shell itself, through `vte_terminal_spawn_async`. There
is no helper process.

| Part | Value |
|---|---|
| argv | `$SHELL`, falling back to `/bin/sh`. Not a login shell. |
| Working directory | the workspace's directory with `~` expanded; if empty or not a directory, `$HOME` |
| Environment | the parent's, minus `GSETTINGS_SCHEMA_DIR`, `GSETTINGS_BACKEND` and anything starting `TK_`; plus `TERM=xterm-256color`, `COLORTERM=truecolor`, `TERM_PROGRAM=terminalko` and `TERM_PROGRAM_VERSION` |
| Flags | `VTE_SPAWN_NO_PARENT_ENVV` |

The development variables are removed because a shell inheriting them would read
its own settings from a development schema directory. **`VTE_SPAWN_NO_PARENT_ENVV`
is what makes the removal stick**: without it VTE merges the environment it is
given into its own, so a variable left out of the list is still present in the
child. The environment is therefore built in full by a pure function, which can be
tested without a display.

When the spawn fails, the tab shows the error in its own area. When the child
exits, the tab closes.

### Fullscreen

`F11` fullscreens the window and takes the header bar away with it: a terminal
using the whole screen should not spend part of it on a header. Moving the pointer
to within four pixels of the top edge brings it back, and it goes again once the
pointer is more than forty-eight pixels down — far enough that using the header
bar does not dismiss it. Leaving fullscreen always restores it, whatever the
pointer was doing.

### The bell

A tab that rings while you are looking elsewhere is marked: the dot beside its
workspace's row, and needs-attention on the tab. Looking at it clears the marks.

A tab that is both selected **and** in a focused window is not marked — you were
already there, and a mark you have to dismiss for something you just saw is noise.
Marking happens only when `visual-bell` is set; the sound is VTE's own.

### Where a tab is

The window subtitle shows the working directory the shell reported through OSC 7,
with the home directory shortened to `~`. A tab's own title is the title the shell
set, else the last component of that directory, else *Terminal*. A shell that
reports nothing leaves the subtitle empty rather than inventing something.

Reading OSC 7 uses `vte_terminal_get_current_directory_uri`, which VTE deprecated
in favour of termprops — but `vte.cwd` is a **URI** termprop and
`vte_terminal_ref_termprop_uri` is unbound in vte4 0.10. Reading it as a string
trips a `VTE-CRITICAL` assertion, so the deprecated accessor is the correct call
here until the bindings catch up.

## Actions and shortcuts

An action that takes a workspace id treats the empty string as "the current
workspace". Accelerators use detailed action names, for example
`win.workspace-new-tab('')`.

| Action | Parameter | Shortcut | Notes |
|---|---|---|---|
| `win.workspace-new` | none | `Ctrl+Shift+N` | opens the create dialog; replaces *new window* |
| `win.workspace-create` | `(ssss)`: name, description, cwd, colour | none | creates without a dialog, so a script can drive the app over `org.gtk.Actions` |
| `win.workspace-select` | `s` | none | |
| `win.workspace-new-tab` | `s` | `Ctrl+Shift+T` | |
| `win.workspace-edit` | `s` | `Ctrl+Shift+,` | opens the dialog prefilled |
| `win.workspace-move-up`, `win.workspace-move-down` | `s` | none | enabled only when the workspace can move that way |
| `win.workspace-remove` | `s` | none | asks first |
| `win.workspace-nth` | `i` | `Ctrl+1`…`Ctrl+9` | out of range does nothing |
| `win.workspace-next`, `win.workspace-previous` | none | `Alt+Down`, `Alt+Up` | no wrap-around |
| `win.tab-close` | none | `Ctrl+Shift+W` | was *close window* |
| `win.tab-overview` | none | `Ctrl+Shift+O` | was *session overview* |

`AdwTabView` supplies its own shortcuts and they are kept, so tab navigation needs
no code of ours:

| Keys | |
|---|---|
| `Ctrl+Tab`, `Ctrl+Shift+Tab` | next, previous tab |
| `Ctrl+Page Down`, `Ctrl+Page Up` | next, previous tab |
| `Ctrl+Shift+Page Down`, `Ctrl+Shift+Page Up` | move the tab right, left |
| `Alt+1`…`Alt+9` | jump to a tab by position |

They are listed in the shortcuts dialog. They do steal those keys from a
full-screen program that wants them; that is accepted, and `AdwTabView`'s
`shortcuts` property is the way to narrow it if it proves a problem.

Unchanged: `copy`, `paste`, `select-all`, `search`, `search-next`,
`search-previous`, `zoom-in`, `zoom-out`, `zoom-reset`, `open-link`, `copy-link`,
`toggle-sidebar` (`F9`), `fullscreen` (`F11`), `close-dialog`; and
`app.preferences` (`Ctrl+,`), `app.shortcuts` (`Ctrl+Shift+?`), `app.about`,
`app.quit` (`Ctrl+Shift+Q`).

Gone: every `session-*` and `folder-*` action, `container-start`, the ssh,
container and root session actions, `session-find`, rename (`F2`), `session-colour`,
`app.new-window`, `app.focus-session` and `win.close`. `Ctrl+Shift+D`,
`Ctrl+Shift+P` and `Ctrl+Shift+Alt+T` are free.

The application is **single-window**: activating it again presents the existing
window instead of making another.

## Edge cases

* **A context-menu command applies to the row it was opened on**, not to the
  selection.
* **A workspace's directory can vanish** after it was set. New tabs fall back to
  `$HOME` and say so in a toast; the setting is left alone, so the workspace works
  again if the directory returns.
* **Changing a workspace's directory does not move its tabs.** A running shell
  cannot be moved, and `cd`-ing it would write into the user's prompt.
* **Removing the last workspace is allowed.** The window then shows a status page
  rather than refusing or silently recreating *Home*.
* **Removing a workspace closes its tabs without asking each one.** The removal
  dialog already said how many tabs, and whether any was busy.
* **Ctrl+9 with three workspaces** does nothing rather than complaining.
* **Stale keys from the earlier session model** (`folders`, `sessions`,
  `scratch-sessions`, `last-selected`, `agent-idle-timeout`, `sidebar-width`) are
  harmless and never read.
* **Drag-and-drop reordering** is not implemented; reordering is by menu. A
  `GtkListBox` makes it possible where the previous sidebar did not.

## Settings

Application schema: `workspaces`, `last-workspace`, `sidebar-visible`, and the
existing preference keys. Workspace schema: `name`, `description`, `cwd`,
`colour`.

`visual-bell` now reads "Mark the tab and its workspace".

## References

* `AdwTabBar`: <https://gnome.pages.gitlab.gnome.org/libadwaita/doc/1-latest/class.TabBar.html>
* `AdwTabView`, including its default keyboard shortcuts: <https://gnome.pages.gitlab.gnome.org/libadwaita/doc/1-latest/class.TabView.html>
* `AdwTabOverview`: <https://gnome.pages.gitlab.gnome.org/libadwaita/doc/1-latest/class.TabOverview.html>
* `AdwSplitButton`: <https://gnome.pages.gitlab.gnome.org/libadwaita/doc/1-latest/class.SplitButton.html>
* `AdwOverlaySplitView`: <https://gnome.pages.gitlab.gnome.org/libadwaita/doc/1-latest/class.OverlaySplitView.html>
* `GtkListBox`: <https://docs.gtk.org/gtk4/class.ListBox.html>
* `GtkPopoverMenu`: <https://docs.gtk.org/gtk4/class.PopoverMenu.html>
* `vte_terminal_spawn_async` and `VTE_SPAWN_NO_PARENT_ENVV`: <https://gnome.pages.gitlab.gnome.org/vte/gtk4/method.Terminal.spawn_async.html>
* `tcgetpgrp(3)`: <https://man7.org/linux/man-pages/man3/tcgetpgrp.3.html>
* Relocatable GSettings schemas: <https://docs.gtk.org/gio/class.Settings.html> (see "Relocatable schemas")
