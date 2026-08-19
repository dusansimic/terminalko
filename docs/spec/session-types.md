# Session types

## User-visible behaviour

A session says what it connects to. The New menu offers each kind, and fills in
what it can: ssh hosts come from the user's ssh configuration, and containers
from whichever runtimes are installed.

| Type | What it does |
|---|---|
| `local` | runs a shell, or the configured command, on this machine |
| `ssh` | `ssh -t` to a host, with an optional port, user and extra arguments |
| `container` | enters a container with podman, docker, toolbox or distrobox |
| `root` | becomes root, or another user, with sudo, run0 or pkexec |

A container that is not running is labelled as such in the menu. A session
configured with `container-autostart` brings its container up when it starts;
otherwise entering a stopped container fails, and says so.

Root sessions default to a **red** accent, because "which terminal am I root in"
should be answerable from across the room, and they always confirm before
closing.

## Mechanism

The kind decides two things and nothing else: what gets executed, and which
environment it needs. Everything downstream — pty ownership, the replay ring,
restart policy, attaching — is identical. That decision is a pure function of the
configuration in `launch.rs`, so all of it is tested without podman, a container,
an ssh server or a password prompt.

```text
local        $SHELL [-l]                     | command
ssh          ssh -t [-p PORT] [EXTRA] [USER@]HOST [remote command]
podman       podman exec --interactive --tty [--workdir DIR]
             --env TERM=… --env COLORTERM=… NAME  SHELL|command
docker       docker exec … (as podman)
toolbox      toolbox run --container NAME SHELL|command
distrobox    distrobox enter NAME -- SHELL|command
sudo         sudo [--user USER] --login | sudo [--user USER] -- command
run0         run0 [--user=USER] [command]
pkexec       pkexec [--user USER] SHELL|command
```

Notes that are easy to get wrong:

* **`ssh -t` is required.** Without it, remote programs behave as if they were in
  a pipe rather than a terminal.
* **A working directory is local only for `local` and `root`.** For ssh it is a
  remote path, sent as a shell-quoted `cd … && exec` command; for a container it
  becomes `--workdir`. Setting it as the child's directory would fail or, worse,
  silently point somewhere else.
* **Containers do not inherit the agent's environment.** podman and docker are
  told `TERM` and `COLORTERM` with `--env`; toolbox and distrobox pass the
  environment through themselves.
* **`sudo --` separates a command from sudo's own options**, so a session that
  runs `dnf -y upgrade` cannot have its arguments eaten.
* **run0 allocates its own pseudo-terminal** and authenticates through polkit,
  which is a nested pty inside ours. Resizing does reach through it: systemd's pty
  forwarding is what run0 uses, and
  `a_resize_reaches_a_terminal_nested_in_another` verifies it with
  `systemd-run --user --pty`, which needs no polkit prompt. sudo remains the
  default because it prompts in the terminal, which is more predictable.

## The command

A session's command is stored as a list and shown as one line, quoted. The line is
split the way a shell would split it — single quotes, double quotes and backslash
escapes — so `git commit -m "two words"` means three arguments and not four.

Nothing is expanded: no variables, no globs, no command substitution. The command
is executed directly rather than through a shell, so `echo $HOME` passes `$HOME`
through literally. Anyone wanting a shell can ask for one: `sh -c "..."`.

While a quote is still open the editor marks the row and keeps the last value that
parsed, because half-typed quotes are the normal state of typing.

## Preflight

Before a pty is allocated:

* the program the kind needs (`ssh`, `podman`, `run0`, …) must be on `PATH`, or
  the session fails with "*ssh* is not installed";
* an ssh session must have a host and a container session a container, or it
  fails with what is missing;
* a container session that asks for it has its container started first, and the
  runtime's own error is passed through if that fails;
* a container session that does **not** ask, whose container is not running, is
  reported as such rather than attempted: the window offers a *Start* button that
  brings the container up for that attempt only, and `terminalkoctl` prints the
  runtime command to do it. Starting something once is not the same as asking for
  it every time, so nothing is written to the configuration.

A runtime that reported nothing, or a container name it does not know, counts as
running — the session is attempted and the runtime's own error is what the user
sees. Offering to start something that may not exist would be worse than trying.

The window shows these in the page where the terminal would have been, and
`terminalkoctl start` prints them and exits non-zero.

## Discovery

The agent asks the tools rather than their sockets, so rootless podman, remote
docker contexts and everything else those tools already handle keep working.

* ssh hosts: `Host` lines in `~/.ssh/config`. Patterns (`*`, `?`, `!`) are
  skipped — `Host *` is a set of defaults, not a place to connect. `Include` is
  not followed.
* containers: `podman ps --all --format json`, `docker ps --all --format
  '{{json .}}'`, `toolbox list --containers`, `distrobox list --no-color`.

Each runtime gets **two seconds**. A wedged daemon — docker with nothing behind
it, a runtime waiting on a network mount — must not take the agent's
responsiveness with it, and a runtime that fails simply has no containers to
offer. Parsing is separated from running, so every format is tested against
recorded output.

Output is drained **while** waiting rather than after the command exits. Waiting
first looks simpler and is wrong: a pipe holds only a page or two, so a command
with more to say blocks writing and never exits. `podman ps --format json`
produces around 13 KiB on a machine with a few containers and did exactly that —
podman appeared to be missing entirely, because every lookup timed out. A test now
runs a command that writes 200 KiB.

## Autostart and privilege

A root session needs **two** settings to start by itself: `autostart` and
`allow-privileged-autostart`. An unattended privilege prompt at login is bad for
the user and worse for security, so wanting it must be said twice. This is
enforced in the model, where no UI path can skip it.

A spec sent over the socket always describes a *local* session. Anything else is
read from the configuration by the agent itself, so no window can ask it to
become root by inventing a command.

## The session editor

`Settings…` on a session's context menu, or `Ctrl+Shift+,`, opens a dialog with
the settings for that session. It has **no confirmation**: changes apply as they
are made, because the configuration is where a session lives and there is nowhere
else to keep a draft.

Only the groups that mean something for the type are shown — an ssh session has
no container to name — and changing the type reveals the right ones. Two rows
follow the type rather than the user:

* a root session's *Confirm Before Closing* is on and cannot be turned off, as
  the model enforces it anyway;
* *Login Shell* is hidden for ssh and container sessions, which decide that
  themselves.

## Settings

`type`, `login-shell`, `ssh-host`, `ssh-port`, `ssh-user`, `ssh-extra-args`,
`container-runtime`, `container-name`, `container-autostart`, `escalation`,
`escalation-user`, `allow-privileged-autostart`.

## References

* `ssh(1)`, in particular `-t`
* `podman-exec(1)`, `docker-exec(1)`, `toolbox-run(1)`, `distrobox-enter(1)`
* `sudo(8)`, `run0(1)`, `pkexec(1)`
