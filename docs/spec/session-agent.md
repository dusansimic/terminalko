# The session agent

## Why it exists

A window must be able to close without taking its work with it. VTE's terminal
grid lives in the window, but the *process* does not have to: if something else
owns the pseudo-terminal, the child never notices the window going away.

`terminalko-agent` is that something else. It owns every pty master, spawns the
children, and hands **duplicates** of the master to windows. While the agent's
copy is open, closing a window cannot deliver `SIGHUP`.

## Division of labour

| | Window (`terminalko`) | Agent (`terminalko-agent`) |
|---|---|---|
| Terminal grid, scrollback, rendering | yes (VTE) | no |
| pty master ownership | a duplicate, while attached | always |
| Spawning children | no | yes |
| Reading the pty | while attached | while **detached**, into a ring buffer |
| Configuration | reads and writes GSettings | reads only |
| Describing the terminal (`TERM`) | no | yes — it spawns the child |

**Exactly one side reads the pty at a time.** Both reading would divide output
between them, so `Session::pump` is a no-op while attached — asserted by a test.

**The window flushes configuration before any request the agent answers by
reading it.** `Start`, `StartContainer` and the `Attach` behind them are all
answered from the session tree, and a GSettings write is not visible in another
process until the backend has committed it — about ten milliseconds with dconf.
Every entry in the New menu writes a session and opens it in one action, so
without `Store::flush()` (`g_settings_sync`) the agent looks up a session that
does not exist yet and answers *no such session*. Flushing costs microseconds
when nothing is outstanding.

The agent does not rely on that alone: a request naming a session the
configuration does not have is **put aside for 150 ms and looked at once more**
before it is refused, which covers writers that forget to flush and backends
that report changes by watching a file. Nothing else from that window is handled
while a request is waiting, so `Start` and the `Attach` sent with it keep their
order — a deferred `Start` would otherwise be overtaken by its own `Attach` and
the session would be called *not running* while it was still being started.

## Attach handover

```text
1. window → Attach{id, columns, rows}
2. agent    stops reading this session
3. agent    drains its ring buffer into `replay`, duplicates the master
4. agent  → Attached{…, replay} + descriptor (SCM_RIGHTS)
5. window   terminal.feed(replay)          — history first…
6. window   Pty::foreign_sync(fd), set_pty — …then live output, in order
```

Nothing is lost between steps 2 and 6: bytes the child wrote and the agent has
not read stay in the kernel's pty buffer and arrive after the replay. Detach is
the mirror — the window drops its descriptor, sends `Detach`, and the agent
resumes reading.

## Transport

A unix socket at `$XDG_RUNTIME_DIR/terminalko/agent.sock`. Frames are a
four-byte big-endian length and a CBOR body; CBOR because terminal output is
bytes, not text.

Descriptors travel as `SCM_RIGHTS` ancillary data on the same `sendmsg` as the
`Attached` frame. Two consequences, both handled:

* **gio cannot do this.** `UnixFDMessage` is not bound in gio-rs 0.22, so
  `Socket::send_message` cannot carry a descriptor. The socket is therefore
  driven with `rustix::net::{sendmsg, recvmsg}` directly, while gio is still used
  to listen, accept and watch for readability.
* **A stream socket has no message boundaries.** Ancillary data arrives with the
  bytes it was sent with, but a reader may see two frames in one `recvmsg`.
  Received descriptors are queued and matched to the message that announces
  them, never assumed to belong to the frame currently being parsed.

## Lifecycle

The window starts the agent on demand, then the agent outlives it:

```text
connect $XDG_RUNTIME_DIR/terminalko/agent.sock
  ├─ ok  → Hello, ListSessions
  └─ no  → flock, double-fork + setsid, exec agent, retry with backoff
```

The double fork reparents the agent away from the window, so it is not killed
with it. It exits when it has no clients **and** no running sessions for
`agent-idle-timeout` seconds (default 300). A single running session keeps it
alive.

**Known limit:** with no systemd unit there is no lingering, so sessions do not
survive logout — the user's session scope is torn down. This is the cost of
on-demand startup and is documented rather than hidden; `loginctl enable-linger`
is the opt-in.

It is said where the switch is, not only here. The session editor's *Keep Running
Without A Window* row names what persistence survives — a closed window, yes; a
logout, no — and the *Session Agent* group in preferences repeats it and offers the
lingering command to copy rather than to run, because it is a system change behind
polkit. Those two strings and this paragraph state the same limit, so socket
activation (#18), which is what would make lingering actually carry sessions across
a logout, changes all three together.

## Restarting

When a session ends and its restart policy says to bring it back, the window keeps
the page: a window that vanished and reappeared would be worse than one that says
what happened. The page shows `exited with N · restarting`, keeps the spent pty
(VTE cannot be asked to let go of one — see above), and **remembers that it is
waiting**. The agent's `StateChanged` for the restarted session is what makes it
ask for the new pty, which then replaces the old one.

Only a page that is waiting does this. Otherwise opening a session — which sends
`Start` and then `Attach` — would attach twice, because `StateChanged` arrives
before `Attached`.

## The replay buffer is not scrollback

While detached, output goes into a fixed ring (2 MiB per session by default).
Reattaching replays it. It is **not** the full scrollback: the grid lived in the
window and died with it, the same trade tmux makes. When the ring has had to drop
output it says so, so the window can show an honest marker rather than a silent
gap.

## What VTE will not do

`vte_terminal_set_pty(terminal, NULL)` **segfaults** on VTE 0.84.1. Not through
misuse: `examples/pty_detach.rs` reproduces it with a plain owned pty, no child,
and nothing else going on. Installing a pty is fine and *replacing* one is fine;
only clearing crashes.

So the window never clears a pty. Nothing needs it:

* a page that closes destroys its terminal, which releases the descriptor;
* a page kept open because its session is restarting holds the spent pty until
  the restarted session's descriptor replaces it.

The session survives either way, because the agent holds its own copy of the
master.

## Environment

The agent spawns the child, so it sets `TERM=xterm-256color`,
`COLORTERM=truecolor`, `TERM_PROGRAM` and `TERM_PROGRAM_VERSION`. A session's own
`env` is applied afterwards and therefore wins.

It also removes its own development variables — `GSETTINGS_SCHEMA_DIR`,
`GSETTINGS_BACKEND`, `TK_AGENT_PATH`, `TK_RUNTIME_DIR` — from what a session
inherits, so an uninstalled build cannot point every shell at its own files.

## Failure modes

* **The agent dying takes every session with it** — all masters close, all
  children get `SIGHUP`. Mitigation is to keep the agent small and panic-free:
  `unwrap` and `expect` are **denied** in this crate, so failures are values.
  Optional per-session `abduco` nesting remains available if this ever bites.
* Reaping does **not** live in `Session`. The agent's main loop uses
  `glib::child_watch_add_local`; tests use `waitpid` directly. Both call
  `mark_exited`, so the state transition has one implementation.
* Signals go to the child's **process group**, not just its leader, so `Ctrl+C`
  stops a pipeline rather than its first process.
* A child gets its own session and controlling terminal (`setsid` +
  `TIOCSCTTY`), without which job control would not work.

## Deviation from the plan

The plan said tokio. The agent uses **glib's main loop** instead: it already
needs GLib for GSettings, and glib gives child watches and socket readiness in
the same runtime. Two runtimes in one small process would have been the harder
thing to keep correct.

## Reading detached sessions

A pty is not a socket, and gio-rs binds neither `UnixInputStream` nor a way to
watch an arbitrary descriptor, so detached sessions are **polled** on a 100 ms
timer instead of woken by readiness. The timer exists only while at least one
session is running *and* detached: an idle agent, and one whose sessions all have
windows, both stay quiet.

## Restart policy

`never`, `on-failure` (a non-zero exit) or `always`. Restarts back off —
250 ms, 500 ms, 1 s, 2 s, 5 s, 15 s, 60 s — and the cap means a session that
cannot start never spins. The history resets once a session settles, so a
long-running session that dies does not inherit an old backoff. An explicit
`Stop` overrides the configured policy: asking for something to stop and having
it come back would be absurd.

## One agent per user

The agent takes an exclusive `flock` on `agent.lock` at startup. A second one,
started by a racing window, finds the lock held and **exits quietly with
success**. Holding the lock also means no other agent is listening, so a socket
left behind by a crash is stale and is removed before listening.

## Progress

Done and tested, including ten end-to-end tests that drive the real agent binary
over its socket:

* descriptor passing (`fdpass`), pty allocation and sizing (`pty`), the replay
  ring (`ring`), session spawn/attach/detach/signal/exit (`session`)
* the protocol and its framing (`terminalko-proto`)
* the socket server, request dispatch, event broadcast (`server`)
* restart policy with backoff, autostart, idle exit (`agent`, `server`)
* the client and on-demand startup (`client`)
* the single-instance lock and stale socket handling (`main`)

The proof that matters: `a_session_outlives_the_window_that_started_it` starts a
session, attaches, then closes the descriptor *and* the socket entirely. A fresh
client connects, finds the session still running, attaches again, and receives
the output the child produced while nothing was attached.

**The window no longer spawns anything.** Opening a session sends `Start` and
`Attach`; the pty arrives over the socket and VTE takes it over. Closing a page
sends `Detach` for a persistent session and `Stop` for one that is not, so
"persistent" now means what it says. The smoke test checks that the agent
outlives the window.

Not yet done: `terminalkoctl`.

## Running it by hand

```sh
cargo run -p terminalko-agent -- --idle-timeout 60
```

`--idle-timeout` overrides the `agent-idle-timeout` setting, which is what the
tests use to avoid waiting five minutes.

Without that option the agent **follows** the setting while it runs: changing it in
preferences applies to the agent already running, rather than the next one to
start, which could be days later. With the option, the command line wins — a test
that asked for a short timeout must not have it changed under it.

Two variables help while developing:

| Variable | Effect |
|---|---|
| `TK_AGENT_PATH` | which agent executable a window starts |
| `TK_RUNTIME_DIR` | where the socket and lock live, overriding `XDG_RUNTIME_DIR` |

`TK_RUNTIME_DIR` exists because moving `XDG_RUNTIME_DIR` is not a way to isolate
an agent: the Wayland socket lives there too, so a window started that way cannot
open a display.

## References

* `SCM_RIGHTS`: `man 7 unix`, `man 3 cmsg`
* `TIOCSCTTY`, `TIOCGPTPEER`: `man 4 tty_ioctl`, `man 2 ioctl_tty`
* VTE foreign pty: <https://gnome.pages.gitlab.gnome.org/vte/gtk4/ctor.Pty.new_foreign_sync.html>
