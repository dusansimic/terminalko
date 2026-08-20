# Preferences

## User-visible behaviour

`Ctrl+,` or the main menu opens application preferences, in two pages:

**Appearance** — use the system monospace font or choose one; palette; scheme
(follow the desktop, light, dark); background transparency; cursor shape and
blinking.

**Behaviour** — scrollback (a line count, or unlimited); bell (sound, and marking
the session); confirm risky pastes; how long the session agent keeps running with
no windows and no sessions. The *Session Agent* group also says where persistence
stops — the agent lives in the login session, so logging out stops it — and offers
`loginctl enable-linger` as a command to copy.

Changes apply as they are made. There is nothing to confirm because GSettings is
where these live and every open terminal is already watching it: the effect is
visible while the dialog is still open.

Per-session settings are a different dialog, reached from the session's own
context menu. Anything here is the default that sessions without an override
follow: a session may set its own **font**, **palette** and **scrollback**, and an
empty value there means "follow these preferences".

A session's scrollback is stored as one number, with `-2` meaning "follow the
preferences" and `-1` meaning unlimited, rather than a separate switch — VTE
already treats `-1` as unlimited, and a second key could disagree with the first.
The dialog shows it as a switch and a line count, where zero keeps everything.

## Edge cases

* **Choosing a font while the system font is in use** is not lost: the choice is
  remembered, the row is insensitive, and turning the switch off brings it back.
* **Unlimited scrollback** is a switch rather than a magic value in the spinner.
  VTE understands `-1`, but a user should not have to.
* The **agent timeout** is asked for in minutes and stored in seconds, and cannot
  be set below a minute — an agent that exits the instant a window closes would
  defeat the point of it.
* Values from a hand-edited `dconf` are brought into range on the next write
  rather than rejected: transparency clamps to 0–95%, font scale to 0.5–4, and a
  scrollback below zero becomes "unlimited".
* **Lingering is shown, not done.** The *Surviving Logout* row copies
  `loginctl enable-linger` and nothing else. It is a change to the login manager's
  policy, behind polkit; a terminal that made it silently would be doing something
  the user never asked for. The row reads no setting and writes none. See
  `session-agent.md`.
* Filling the dialog in does not write anything back: a `loading` flag guards
  every handler, without which showing a value would count as changing it.

## Mechanism

`AdwPreferencesDialog` with `AdwSwitchRow`, `AdwComboRow`, `AdwSpinRow` and a
`GtkFontDialogButton`. The palette list comes from the palette table rather than
the template, so adding a palette needs no UI change.

## Settings

`font`, `use-system-font`, `font-scale`, `palette`, `theme`, `transparency`,
`cursor-shape`, `cursor-blink`, `scrollback-lines`, `audible-bell`,
`visual-bell`, `paste-guard`, `agent-idle-timeout`.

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
