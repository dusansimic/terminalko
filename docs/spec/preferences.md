# Preferences

## User-visible behaviour

`Ctrl+,` or the main menu opens application preferences, in two pages:

**Appearance** — use the system monospace font or choose one; palette; scheme
(follow the desktop, light, dark); cursor shape and blinking.

**Behaviour** — scrollback (a line count, or unlimited); bell (sound, and marking
the tab and its workspace); confirm risky pastes.

Changes apply as they are made. There is nothing to confirm because GSettings is
where these live and every open terminal is already watching it: the effect is
visible while the dialog is still open.

Everything here applies to every tab. There are no per-workspace or per-tab
overrides: a font, palette or scrollback that differed between tabs would need a
second place to look when something is not as expected, and workspaces are told
apart by their colour instead.

Scrollback is shown as a switch and a line count, where zero keeps everything.

## Edge cases

* **Choosing a font while the system font is in use** is not lost: the choice is
  remembered, the row is insensitive, and turning the switch off brings it back.
* **Unlimited scrollback** is a switch rather than a magic value in the spinner.
  VTE understands `-1`, but a user should not have to.
* Values from a hand-edited `dconf` are brought into range on the next write
  rather than rejected: font scale clamps to 0.5–4, and a scrollback below zero
  becomes "unlimited".
* Filling the dialog in does not write anything back: a `loading` flag guards
  every handler, without which showing a value would count as changing it.

## Mechanism

`AdwPreferencesDialog` with `AdwSwitchRow`, `AdwComboRow`, `AdwSpinRow` and a
`GtkFontDialogButton`. The palette list comes from the palette table rather than
the template, so adding a palette needs no UI change.

## Settings

`font`, `use-system-font`, `font-scale`, `palette`, `theme`, `cursor-shape`,
`cursor-blink`, `scrollback-lines`, `audible-bell`, `visual-bell`,
`paste-guard`.

`visual-bell` reads "Mark the tab and its workspace". Workspaces and the last
selected one are stored beside these; see `workspaces.md`.

## The shortcuts window

`Ctrl+Shift+?` shows `AdwShortcutsDialog` (libadwaita 1.8, which replaces the
deprecated `GtkShortcutsWindow`). Its contents are built in code from one list in
`crates/terminalko/src/shortcuts.rs` rather than a template, so a shortcut cannot
be described there differently from how it is bound.

Only keyboard shortcuts belong in it: `GtkShortcutLabel` cannot render a pointer
gesture, and handing it something like `<Control>Button1` makes it complain —
fatally, under `G_DEBUG=fatal-warnings`. A test parses every accelerator in the
list with `gtk_accelerator_parse` to catch exactly that.

## References

* <https://gnome.pages.gitlab.gnome.org/libadwaita/doc/1-latest/class.PreferencesDialog.html>
* <https://docs.gtk.org/gtk4/class.FontDialogButton.html>
