# Contributing to Terminalko

## The licence rule (read this first)

Terminalko is **BSD-2-Clause**. GNOME Console (`kgx`) and Ptyxis, the two
closest prior-art terminals, are **GPL-3.0-or-later**.

**Do not copy, transcribe, or translate code from any GPL/LGPL project into
this repository.** Rewriting a C function in Rust is still a derivative work —
the licence does not care that the language changed. A single contaminated
function makes the whole codebase unredistributable under BSD-2.

What *is* allowed, and is how this project was designed:

* Reading the **public API documentation** of the libraries we link against
  (VTE, GTK, libadwaita, GLib).
* **Observing the behaviour** of other terminals as a user, and describing it.
* Reading the **published architecture** of other projects. Ideas are not
  copyrightable; their source code is.
* Adapting code from **permissively licensed** projects (MIT, BSD, Apache-2.0,
  ISC) — with an entry in `NOTICE` in the same commit.

## The two-step rule for any feature another terminal also has

1. **Spec.** Use the other terminal as a *user*. Write
   `docs/spec/<feature>.md`: what the user does, what the terminal does, which
   documented API produces that, and the edge cases. Cite public references
   only (library docs, man pages, XTerm `ctlseqs`).
2. **Implement.** From the spec, with no other implementation open. Review the
   result against the spec, not against another codebase.

This is not ceremony. It is the difference between a defensible BSD-2 codebase
and one that cannot be shipped.

## Before pushing

    ./build-aux/ci.sh

Runs `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`, and a
release build.

With a display available, also run the smoke test, which exercises the real
application rather than only its units:

    ./build-aux/smoke.sh

It runs on a private D-Bus session and uses `GSETTINGS_BACKEND=keyfile` with a
temporary `XDG_CONFIG_HOME`. Do not
be tempted to isolate settings with `XDG_CONFIG_HOME` alone: dconf proxies
writes to a session service with its own environment, so writes would land in
your real database while reads came from the temporary one.
