# Colour palettes

## User-visible behaviour

A palette supplies the sixteen ANSI colours plus a foreground, background and
cursor colour. Each palette carries **two schemes**: `night` (dark background)
and `day` (light background).

Which scheme is used follows the `theme` setting:

| `theme` | Scheme |
|---|---|
| `auto` (default) | follows the desktop light/dark preference, live |
| `day` | always the light scheme |
| `night` | always the dark scheme |

Changing `palette`, `theme`, or `transparency` re-colours every open terminal
immediately, with no restart and no respawn.

## Mechanism

* `vte_terminal_set_colors(fg, bg, palette, palette_size)` sets all of it in one
  call — bound as `TerminalExtManual::set_colors(Option<&RGBA>, Option<&RGBA>,
  &[&RGBA])`. Passing sixteen entries defines the ANSI colours; VTE derives the
  256-colour cube itself.
* `vte_terminal_set_color_cursor` sets the cursor colour separately.
* The desktop preference is `AdwStyleManager:dark`. Watching `notify::dark`
  covers both the user flipping the system setting and the app being told to
  prefer light/dark.
* Colours are parsed with `gdk::RGBA::parse`, which accepts `#rrggbb`.

## Edge cases

* **Transparency** multiplies into the background alpha only. Real see-through
  windows additionally need the window's own background to be non-opaque, which is
  CSS work that has not been done — and the setting was never asked for. Issue
  [#4](https://git.d4s4.xyz/dusan/terminalko/issues/4) decides whether to finish it
  or remove it. Until then values above 0 dim the terminal background against the
  window rather than the desktop.
* A palette must define exactly sixteen colours. This is enforced by the type
  (`[&str; 16]`), so a malformed palette cannot compile.
* An unknown palette id in GSettings falls back to the built-in default rather
  than failing; a stale id from a future version must not break startup.
* Every built-in palette's hex strings are parsed in a unit test, so a typo in
  palette data fails `cargo test` rather than showing up as a wrong colour.

## Settings

`palette` (s), `theme` (enum auto/day/night), `transparency` (d, 0.0–0.95).

## References

* VTE: <https://gnome.pages.gitlab.gnome.org/vte/gtk4/method.Terminal.set_colors.html>
* libadwaita: <https://gnome.pages.gitlab.gnome.org/libadwaita/doc/1-latest/class.StyleManager.html>
* GDK: <https://docs.gtk.org/gdk4/method.RGBA.parse.html>
* Solarized: <https://ethanschoonover.com/solarized/>
* Nord: <https://www.nordtheme.com/docs/colors-and-palettes>
* Tango: <https://en.wikipedia.org/wiki/Tango_Desktop_Project>
