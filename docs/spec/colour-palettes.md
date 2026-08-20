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

## The default palette

The built-in default, `terminalko`, is drawn from the [GNOME HIG
palette](https://developer.gnome.org/hig/reference/palette.html) so that
terminal output sits inside the rest of the desktop rather than beside it. Its
sixteen colours are named HIG steps: normals at steps 3–4 by night and 4–5 by
day, brights at steps 1–2 and 3–4. Red and magenta run one step lighter at
night than that pattern would give, because Red 4 and Purple 3 fall below 3:1
against the background.

The backgrounds are libadwaita's greys. A terminal is a *view* inside a window,
so the night background is `view_bg_color` (`#1d1d20`), one step below
`window_bg_color` (`#222226`). libadwaita's light `view_bg_color` is plain
white, so the day scheme uses HIG Light 2 (`#f6f5f4`) instead, keeping the same
recessed relationship against the light window at `#fafafb`.

The HIG defines no cyan, and ANSI requires one. The cyan slots — along with the
teal and pink the session accents need — are derived, per step, by
interpolating the neighbouring HIG ramps in Oklch: average the lightness and the
chroma, take the shortest-arc hue midpoint. The ramps and the recipe are
recorded on `ACCENTS` in `crates/terminalko/src/accent.rs`, so they can be
regenerated rather than guessed at.

The session accents use the same palette, at step 2 by night and step 4 or 5 by
day, so a session's colour in the sidebar and its terminal output agree.

Every colour in the default palette is checked against its own background at
test time and must clear 3:1. Five exemptions are written into the test with
their reasons: ANSI black, which is meant to vanish into a dark background;
Green 5 by day at 2.99:1, which is as dark as HIG green goes; and the day bright
row, which is inherently weak because "bright" means lighter and lighter on a
light background is low contrast. Making the day brights darker than the day
normals would fix it, but that is a change of convention and wants its own
palette.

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
* GNOME HIG palette: <https://developer.gnome.org/hig/reference/palette.html>
