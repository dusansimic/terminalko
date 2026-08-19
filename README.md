# Terminalko

A terminal emulator organised around **sessions** instead of tabs: a vertical
session sidebar with folders, sessions you configure once and start
automatically, per-session colour highlighting, and sessions that keep running
when their window closes.

Built on [VTE](https://gitlab.gnome.org/GNOME/vte) with GTK 4 and libadwaita.

## Status

**M1 in progress.** One terminal in a GTK4 window: spawns your shell, tracks the
title via VTE termprops, copy/paste/select-all, geometry saved to GSettings, four
colour palettes with day/night schemes that follow the desktop preference, and
zoom. The session sidebar, the session agent and persistence land in M2–M3.

Implemented so far, per `docs/spec/`: colour palettes, font and zoom.

## Build dependencies (Fedora 44)

```sh
sudo dnf install cargo rust rustfmt clippy rust-analyzer \
    gtk4-devel libadwaita-devel vte291-gtk4-devel glib2-devel \
    blueprint-compiler meson ninja-build \
    desktop-file-utils libappstream-glib
```

Minimum versions, enforced by `meson.build`: GTK 4.20, libadwaita 1.9,
VTE 0.78, GLib 2.84, Rust 1.85 (edition 2024).

## Running from a checkout

```sh
cargo run -p terminalko
```

No install step is needed. `build.rs` compiles the blueprint UI, embeds the
resource bundle, and compiles the GSettings schema into `OUT_DIR`; a debug build
points `GSETTINGS_SCHEMA_DIR` at it. A checkout build uses the application ID
`me.dusansimic.terminalko.Devel`, so it never activates an installed copy — but
it shares preferences with it, since the schema ID is deliberately profile
independent.

`mprocs` starts the app alongside lint and test processes:

```sh
mprocs
```

## Installing

```sh
meson setup build --prefix=/usr/local
meson compile -C build
meson install -C build
```

`-Dprofile=development` builds a debug binary with the `.Devel` application ID.

## Repository layout

| Path | What it is |
|---|---|
| `crates/terminalko` | GUI binary — application, window, terminal widget |
| `crates/terminalko-config` | GSettings access, shared with the future agent and CLI |
| `ui/*.blp` | Blueprint templates, compiled by `build.rs` |
| `data/` | GSettings schema, desktop entry, AppStream metainfo, icons |
| `docs/spec/` | Behaviour specs written before implementation (see `CONTRIBUTING.md`) |
| `build-aux/` | `cargo-build.sh` (meson glue), `ci.sh` |

## Configuration

There is no configuration file. Preferences and, from M2, the session tree live
in GSettings under `/me/dusansimic/terminalko/`, and the GUI is the only writer.

```sh
dconf dump /me/dusansimic/terminalko/     # inspect or back up
```

## Licence

BSD-2-Clause. See `LICENSE`.

Terminalko links GTK, libadwaita and VTE, which are LGPL: they are **linked
dynamically** so that users can replace them, and no code from any GPL/LGPL
project is copied into this tree. `CONTRIBUTING.md` explains the rule and the
process for features other terminals also have; `NOTICE` records every
permissively licensed snippet that was adapted.
