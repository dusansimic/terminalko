# The session model

## User-visible behaviour

Terminalko is organised around **sessions**, not tabs. A session is a
configuration — a name, a colour, what to run, where — that exists whether or
not it is currently running. Sessions live in **folders**, one level deep;
sessions in no folder are shown as *Scratch*.

Creating, renaming, recolouring, reordering and deleting sessions all persist
immediately. Closing a session's terminal does not delete the session, and
closing the window does not either.

On first run, when there is nothing configured, one session named *Terminal* is
created so the window is usable rather than empty.

## Storage

Everything is in GSettings; there is no configuration file, and the GUI is the
only writer.

```text
/me/dusansimic/terminalko/             folders=[…]  scratch-sessions=[…]  sessions=[…]
/me/dusansimic/terminalko/folders/ID/  name colour sessions=[…]
/me/dusansimic/terminalko/sessions/ID/ name colour type command cwd env …
```

Folders and sessions use **relocatable schemas** instantiated per UUID, the same
pattern GNOME Terminal uses for profiles. This gives per-key change
notification, `dconf-editor` browsability and free scriptability, and avoids
rewriting one large blob on every keystroke.

Three deliberate choices:

* **Membership lives in exactly one place** — each folder's `sessions` list. A
  session does not record its folder, so the two can never disagree. Moving a
  session between folders rewrites the two lists concerned and touches nothing
  else; the session's own keys are not involved.
* **Order is the list order.** GSettings has no ordered map; reordering rewrites
  one list key.
* **`sessions` at the top level is an index of everything that exists**, because
  GSettings cannot enumerate relocatable instances. Without it, a session whose
  list entry was lost would be invisible *and* unreachable, left behind in
  dconf forever.

Deleting resets every key of the instance (via `SettingsSchema::list_keys`), so
nothing is left in the backend.

**Writing is not the same as being readable elsewhere.** The dconf backend
acknowledges a write in the process that made it and forwards it to
`dconf-service`; another process reads the old value for about ten milliseconds
afterwards. The agent reads this tree, so anything that writes here and then asks
the agent to act on what it wrote must call `Store::flush()` in between. See
[the session agent](session-agent.md).

## Edge cases

* **A half-written tree is repaired, not deleted.** `tidy()` runs at startup: a
  session in the index that no list references is **adopted as unfiled**, and a
  reference to a session that is not in the index is dropped. A session with
  real configuration in it must never vanish because a list key was written and
  the process died before the other one was.
* `tidy()` is idempotent — running it on a healthy tree changes nothing.
* Deleting a folder either keeps its sessions (as unfiled) or deletes them with
  it. The caller decides; the model does not guess — the GUI asks.
* **An empty folder is a folder.** It is kept in `folders` and reported by
  `layout()` with an empty session list, and `tidy()` leaves it alone. The
  sidebar draws it with a placeholder row; see `session-sidebar.md`.
* A session with an empty name shows as *Untitled* rather than as a blank row.
* A session's colour falls back to its folder's; an unfiled session simply has
  no accent.
* A `type` or `restart` value from a newer version falls back to `local` /
  `never` instead of failing, so a downgrade cannot break startup.
* **A root session always confirms before closing**, whatever `confirm-close`
  says. That is enforced in the model, not the UI, so no code path can skip it.
* Closing only asks when there is something to lose: the session is running, it
  is **not** persistent (a persistent one keeps running, so there is nothing to
  confirm), and it is configured to ask. Cancelling leaves the page and the
  session exactly as they were.

## Everything persists

Every session is in the configuration, including one created ad hoc with
`Ctrl+Shift+T`; those simply belong to no folder and appear under *Scratch*. Such
a session arrives already named and placed — after the directory it starts in,
see `session-sidebar.md` — so *Untitled* is only reachable by clearing a name by
hand.

This is a deliberate departure from the original plan, which had scratch sessions
exist only in the running window until explicitly saved. Persisting them is
better: a session is a name, a colour and a place, and losing that because a
window closed is a worse surprise than finding a session still listed. Deleting
one is a menu item away.

## Testing

The model is in `terminalko-config` and has no GTK dependency, so it is tested
headless with `GSETTINGS_BACKEND=memory`. Tests share one process-wide backend,
so they take a lock and start from an empty tree.

## References

* GSettings relocatable schemas: <https://docs.gtk.org/gio/type_func.Settings.new_with_path.html>
* `g_settings_schema_list_keys`: <https://docs.gtk.org/gio/method.SettingsSchema.list_keys.html>
