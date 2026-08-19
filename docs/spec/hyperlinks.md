# Hyperlinks and the context menu

## User-visible behaviour

Text that looks like a link gets a pointer cursor on hover. **Ctrl+click**
opens it; a plain click never does, because output full of URLs would otherwise
launch a browser on a stray click.

Right-click opens a context menu. When there is a link under the pointer the
menu gains **Open Link** and **Copy Link** above the usual Copy / Paste /
Select All.

Three kinds of text are recognised:

| Kind | Example | Opened as |
|---|---|---|
| URI with a scheme | `https://example.com/a` | as-is |
| Bare host | `www.example.com/a` | `https://` prefixed |
| Email address | `dusan@example.com` | `mailto:` prefixed |

An explicit OSC 8 hyperlink always wins over pattern matching: the program
stated what it meant, so guessing would only get in the way.

## Mechanism

* `vte_terminal_match_add_regex` registers each pattern and returns a tag;
  `vte_terminal_match_set_cursor_name(tag, "pointer")` gives the hover cursor.
* `vte_terminal_check_match_at(x, y)` returns the matched text and its tag,
  which maps back to the kind. `vte_terminal_check_hyperlink_at(x, y)` returns
  an OSC 8 target and is consulted first.
* Patterns are PCRE2, compiled with `PCRE2_UTF | PCRE2_NO_UTF_CHECK |
  PCRE2_MULTILINE | PCRE2_CASELESS`. The flags are raw numbers because the
  bindings do not re-export PCRE2's constants; the values come from `pcre2.h`.
* Opening goes through `GtkUriLauncher`, so it works identically inside a
  sandbox.
* **The context menu is our own.** VTE has a `setup-context-menu` signal, but
  vte4 0.10 does not bind it — its `VteEventContext` argument is an unsupported
  type — so a `GtkGestureClick` on the secondary button drives a
  `GtkPopoverMenu` instead.

## Edge cases

* **Trailing punctuation.** A URL at the end of a sentence must not swallow the
  full stop, so the last character of a match may not be one of
  `. , ; : ! ? )`. Those characters are still allowed *inside* a URL.
* **Delimiters.** Quotes, brackets, braces and backslashes cannot appear in a
  match at all: links are routinely printed inside them.
* **Patterns are Terminalko's own.** They were written for this project, not
  taken from another terminal.
* A pattern that fails to compile logs a warning and disables that one pattern;
  it never prevents the terminal from starting. `patterns_compile` makes that
  path unreachable in practice.
* The popover is a child widget of the terminal, so it is unparented in
  `dispose` — GTK4 warns about finalising a widget that still has children, and
  the smoke test runs with `G_DEBUG=fatal-warnings`.

## Settings

None. Link handling is always on.

## References

* VTE: <https://gnome.pages.gitlab.gnome.org/vte/gtk4/method.Terminal.match_add_regex.html>
* OSC 8: <https://gist.github.com/egmontkob/eb114294efbcd5adb1944c9f3cb5feda>
* PCRE2 flags: `man pcre2api`
* GTK: <https://docs.gtk.org/gtk4/class.UriLauncher.html>
