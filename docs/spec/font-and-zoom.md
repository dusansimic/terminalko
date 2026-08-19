# Font and zoom

## User-visible behaviour

The terminal renders in the desktop monospace font unless a font is configured
explicitly. Zoom scales that font without changing the configured size:

| Keys | Action |
|---|---|
| `Ctrl` `+`, `Ctrl` `=`, `Ctrl` `KP_Add` | one step larger |
| `Ctrl` `-`, `Ctrl` `KP_Subtract` | one step smaller |
| `Ctrl` `0`, `Ctrl` `KP_0` | back to 100% |

Zoom moves along a fixed ladder: 0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.1, 1.2, 1.4,
1.6, 1.8, 2.0, 2.5, 3.0, 3.5, 4.0. A ladder rather than repeated multiplication
means stepping out and back in lands exactly where it started.

Zoom currently applies to every terminal, because `font-scale` is one global
preference. Per-session font overrides arrive with the session model, and will
take precedence over the global value.

## Mechanism

* `vte_terminal_set_font_desc` takes a `PangoFontDescription`, parsed from the
  configured string with `pango_font_description_from_string`.
* `vte_terminal_set_font_scale` applies the multiplier; VTE keeps the cell grid
  consistent, so the window reflows rather than clipping.
* The desktop font comes from `org.gnome.desktop.interface monospace-font-name`.
  That schema belongs to gsettings-desktop-schemas, which is not guaranteed
  present, so it is looked up before use and falls back to `Monospace 11`.

## Edge cases

* Both `+` and `=` are bound: on most layouts `+` needs Shift, and users expect
  `Ctrl` `=` to work too. Keypad variants are bound separately because GDK
  reports them as distinct keyvals.
* Zoom writes the setting rather than touching the widget, so every window
  updates through the normal `changed` handler and nothing can drift.
* The scale is clamped to the schema range (0.5–4.0) on write, so a hand-edited
  dconf value cannot push the font to an unusable size.
* An empty `font` with `use-system-font` false means "system font" too, rather
  than an unrenderable empty description.

## Settings

`font` (s), `use-system-font` (b), `font-scale` (d, 0.5–4.0).

## References

* VTE: <https://gnome.pages.gitlab.gnome.org/vte/gtk4/method.Terminal.set_font_scale.html>
* Pango: <https://docs.gtk.org/Pango/type_func.FontDescription.from_string.html>
