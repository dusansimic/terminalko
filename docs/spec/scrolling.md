# Scrolling

## User-visible behaviour

The terminal scrolls like every other GTK application on the desktop, because
the same widget does the scrolling: the `GtkScrolledWindow` the terminal sits
in.

| Input | What happens |
|---|---|
| Two-finger trackpad | The output follows the finger, and keeps gliding when the finger lifts. |
| Mouse wheel | One detent moves a few lines, growing slowly with the window height. |
| Scrollbar drag, click in the trough | Drag follows the pointer; a click in the trough moves one screen. |
| A keypress while scrolled up | The view returns to the bottom and stays there. |
| Output arriving while scrolled up | The view stays where it is. |

Scrolling is vertical only: the terminal reflows to the window width, so there
is nothing to scroll sideways and the horizontal scrollbar is disabled.

## Mechanism

The terminal is a `GtkScrollable` inside a `GtkScrolledWindow`
(`ui/page.blp`), and two VTE properties decide which of the two actually
scrolls:

* `vte_terminal_set_enable_fallback_scrolling(FALSE)` — VTE's own scroll
  handling is a *fallback*, for a terminal with no scrolling parent. It is on by
  default, and while it is on VTE handles every scroll event on the widget and
  stops it there, so the parent never sees one. Turning it off hands scrolling
  to the `GtkScrolledWindow`.
* `vte_terminal_set_scroll_unit_is_pixels(TRUE)` — makes the vertical
  adjustment count pixels rather than lines.

**Both, or neither.** The fallback path measures its steps in lines and treats
each delta as one mouse-wheel detent, moving `max(1, ceil(rows / 10))` lines per
unit. `GtkScrolledWindow` instead asks `gdk_scroll_event_get_unit()` what the
delta means and scales accordingly, but it can only be pixel-exact about a
`GDK_SCROLL_UNIT_SURFACE` delta if the adjustment it writes to is in pixels.
Leave fallback scrolling on and the trackpad is unusably fast; turn it off
without pixel units and a pixel delta is spent as that many *lines*, which is
just as bad.

Why the units matter this much: `GDK_SCROLL_UNIT_WHEEL` deltas count detents,
about ±1 per click of the wheel, whereas `GDK_SCROLL_UNIT_SURFACE` deltas count
pixels of finger travel, a couple of dozen per frame of a flick. Code that
cannot tell them apart has to guess, and guessing "detent" is wrong by roughly
the height of the window.

Kinetic scrolling, the glide after the finger lifts and the soft overshoot at
either end, is `GtkScrolledWindow` behaviour that comes with the same change.

`scroll-on-keystroke` is on and `scroll-on-output` is off: typing brings the
view back to the prompt, while a build spewing output does not yank the view
away from whatever is being read.

## Edge cases

* **A keystroke during a glide.** VTE moves the adjustment to the bottom on a
  keypress; `GtkScrolledWindow` is still animating a fling and its next frame
  overwrites that. Terminalko catches keys on the capture phase, before VTE
  sees them, and drops the pending fling by toggling `kinetic-scrolling` off and
  on. A modifier pressed on its own is ignored, matching VTE, which does not
  scroll for modifiers either. The toggle is skipped when the view is already at
  the bottom, which is the common case.
* **Zooming while scrolled up.** With the adjustment in pixels a change of font
  size changes the cell height, and so the meaning of every value in it. VTE
  rescales its bounds and value when the char size changes, so the position is
  kept.
* **Mouse-aware applications** (`htop`, an editor with mouse reporting on)
  still receive scroll as button events: VTE handles mouse tracking before it
  reaches the fallback path, so turning the fallback off does not affect them.
* **Alternate-screen applications** (`less`, `man`, an editor without mouse
  reporting) scroll far too fast with a trackpad, and this is not something the
  application can fix. VTE turns scroll into synthetic arrow keys for them —
  DEC private mode 1007, which VTE enables by default — using the same
  detent-shaped arithmetic as the fallback path, and that branch runs before the
  fallback check. There is no public API to ask whether the terminal is on the
  alternate screen or has mode 1007 set, so there is nothing to hook. It needs
  fixing in VTE, where the delta should be scaled by its `GdkScrollUnit` before
  being multiplied into lines.
* **X11 sessions never showed the problem.** The X11 GDK backend reports every
  scroll as `GDK_SCROLL_UNIT_WHEEL`, so the fallback path's assumption held
  there. Only the Wayland backend reports `GDK_SCROLL_UNIT_SURFACE`.
