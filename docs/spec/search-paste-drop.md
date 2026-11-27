# Search, paste guard, drop

## Search

`Ctrl+Shift+F` reveals the search bar and focuses it. Typing searches as you
go; `Enter` or `Ctrl+Shift+G` goes to the next match, `Ctrl+Shift+H` to the
previous one. `Escape` closes the bar, clears the search and returns focus to
the terminal. Search wraps around the buffer. It belongs to the tab: each tab
searches its own output, and the bar follows the tab you are looking at.

Search terms are **literal**: they are escaped before compiling, so searching
for `a.b` or `$PATH` finds that text instead of quietly behaving as a regular
expression. Matching is case-insensitive; a match-case toggle can come later
without changing this contract.

Mechanism: `vte_terminal_search_set_regex` with a regex from
`vte_regex_new_for_search`, plus `search_find_next` / `search_find_previous`
and `search_set_wrap_around(true)`. Terms are escaped with
`g_regex_escape_string`.

Edge case: the search bar deliberately does **not** set
`key-capture-widget`. That property routes stray typing into the entry, which
would steal keystrokes from the terminal — the opposite of what a terminal
needs.

## Paste guard

Pasting text that spans more than one line, or that is longer than 1024
characters, asks for confirmation first and shows the first ten lines. A single
line pastes immediately. The guard can be turned off with the `paste-guard`
setting.

The reason is the classic hazard: copied text with a trailing newline runs the
moment it lands, and a copied block runs every line in it.

**On confirmation, VTE performs the paste** — the code calls
`vte_terminal_paste_clipboard()` rather than feeding the text it already read.
That keeps bracketed-paste framing exactly as the shell expects; feeding the
bytes directly would drop the framing and change how the shell treats the
input.

Edge cases: a trailing newline alone triggers the guard, because that is the
dangerous case rather than a harmless one. Clipboard reads are asynchronous and
can fail or return nothing, which is treated as empty text.

## Drop

Dropping files types their paths at the prompt, shell-quoted and
space-separated. Dropping text types it verbatim.

Quoting uses single quotes, inside which no character is special, and splices
literal single quotes as `'\''`. Paths made only of safe characters are left
unquoted so the common case stays readable. A dropped file with no local path
(a remote URI) is typed as its URI.

Mechanism: a `GtkDropTarget` accepting `GdkFileList`, `GFile` and strings;
`vte_terminal_feed_child` types the result.

Edge case: dropping is not guarded like pasting. A drop is an explicit,
deliberate gesture, and nothing is executed — the text is typed, not run.

## Settings

`paste-guard` (b).

## References

* VTE search: <https://gnome.pages.gitlab.gnome.org/vte/gtk4/method.Terminal.search_set_regex.html>
* Bracketed paste: <https://invisible-island.net/xterm/ctlseqs/ctlseqs.html>
* GTK drop: <https://docs.gtk.org/gtk4/class.DropTarget.html>
