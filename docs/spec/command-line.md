# terminalkoctl

## What it is for

Looking at and steering sessions from a shell. Runtime operations only: creating,
renaming and deleting sessions belong to the window, which is the **only writer**
of the configuration. `terminalkoctl` reads it.

```sh
terminalkoctl list                 # every session, what it is doing, what it runs
terminalkoctl start api            # by id, name, or an unambiguous prefix
terminalkoctl stop api
terminalkoctl signal api 2         # to the session's process group
```

## Naming a session

Ids are UUIDs, which nobody types, so a session may be named instead. In order:
an exact id, an exact name (case ignored), then a unique prefix of a name. An
ambiguous prefix is refused and lists what it matched — starting the wrong session
because two names begin alike would be worse than asking again.

An exact name wins over being a prefix of another: with sessions called `api` and
`api docs`, `start api` means `api`.

## What it prints

`list` is a table of `STATE`, `RUNNING`, `FOLDER`, `NAME`, where `RUNNING` is the
pty's foreground job — `vim`, `cargo` — as the agent reports it. Sessions the agent
still has but the configuration no longer mentions are listed too, or they would be
invisible and unstoppable.

With no agent running, `list` says so on standard error and still shows what is
configured, all of it stopped. That is not a failure: the configuration is
readable without an agent.

## Edge cases

* `start` **waits** for the agent's answer rather than returning immediately, so a
  session that cannot start prints the reason and exits non-zero. Without that, an
  ssh session with no host would look like a success.
* A container session whose container is not running prints the runtime command
  that would start it. The window offers a button for the same thing; a shell gets
  something it can run.
* Signals go to the session's **process group**, as a terminal does, so `signal 2`
  interrupts a pipeline rather than only its first process.
* Output is a table for people. It is not a stable interface for scripts; if
  something needs parsing, add a flag rather than parsing the table.

## Testing

`crates/terminalko-ctl/tests/cli.rs` drives the real `terminalkoctl` and
`terminalko-agent` binaries with a temporary settings backend and runtime
directory. It needs no display, so it runs in CI. Note that `cargo test` does not
rebuild another crate's binary — `build-aux/ci.sh` builds the workspace first for
exactly this reason.
