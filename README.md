# Terminalko

A terminal emulator organised around **sessions** instead of tabs: a vertical
session sidebar with folders, sessions you configure once and start
automatically, per-session colour highlighting, and sessions that keep running
when their window closes.

Built on [VTE](https://gitlab.gnome.org/GNOME/vte) with GTK 4 and libadwaita.

## Status

**M2 landed.** Sessions in a vertical sidebar with folders, accent colours,
saved layout, plus a working terminal underneath: four colour palettes with
day/night schemes following the desktop preference, zoom, link recognition with a
context menu, per-session output search, a paste guard, and drag-and-drop of
files and text.

**M3 in progress.** `terminalko-agent` works: it owns the pseudo-terminals,
speaks a framed CBOR protocol over a unix socket, passes pty descriptors with
`SCM_RIGHTS`, replays output buffered while nothing was attached, restarts
sessions with backoff, autostarts those configured for it, allows only one agent
per user, and exits by itself once it has no windows and no sessions. Ten
end-to-end tests drive the real binary, including a session that survives its
window disconnecting entirely.

**The window uses it.** Opening a session asks the agent to start it and hands
the terminal the pty that comes back; closing a page detaches a persistent
session and stops one that is not. Sessions marked persistent keep running when
their window closes, and reattaching replays the output produced in between.

`terminalkoctl` looks at and steers sessions from a shell, so M3 is complete.

**M4 in progress.** Sessions can be local, ssh, container (podman, docker,
toolbox or distrobox) or root (sudo, run0 or pkexec). The New menu is filled from
the user's ssh configuration and the containers the installed runtimes know
about. Misconfigured sessions fail with a reason instead of a dead terminal.

Each session has a settings dialog (`Ctrl+Shift+,`) showing only what its type
needs, and application preferences live behind `Ctrl+,`.

**M5 in progress.** Sessions show what they are running and whether that is root,
the window says where the shell is, sessions that ring while you are elsewhere are
marked, sessions can carry their own font and palette, closing something still
running asks first, a session that ends unwatched raises a notification, and
`Ctrl+Shift+P` / `Ctrl+Shift+O` find a session and show them all.

An rpm builds offline from vendored crates, runs the whole test suite in
`%check`, and is smoke tested by driving the binaries out of the package itself
(see below). Remaining work is tracked as issues:
drag-reorder in the sidebar, export/import of the session tree, i18n, and a
Flatpak manifest.

Specified and implemented, see `docs/spec/`: colour palettes, font and zoom,
hyperlinks, search/paste/drop, the session model, the session sidebar, the
session agent, session types, preferences.

| Keys | |
|---|---|
| `Ctrl+Shift+C` / `V` / `A` | copy, paste, select all |
| `Ctrl+Shift+F` | find in output (`Ctrl+Shift+G` / `H` for next / previous) |
| `Ctrl` `+` / `-` / `0` | zoom in, out, reset |
| `Ctrl+Shift+N` / `W` | new window, close window |
| `Ctrl+Shift+T` / `D` | new session, new folder |
| `Ctrl+Shift+Alt+T` | new session, asking for a name |
| `F2` | rename the selected session |
| `Ctrl+Shift+,` / `Ctrl+,` | session settings, application preferences |
| `Ctrl+1`…`Ctrl+9` | jump to a session by position |
| `Alt+Up` / `Alt+Down` | previous / next session |
| `F9` | show or hide the sidebar |
| `Ctrl+Shift+P` / `O` | find a session, show all sessions |
| `F11` | fullscreen |
| `Ctrl+Shift+?` | keyboard shortcuts |
| `Ctrl`-click | open the link under the pointer |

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

`build-aux/smoke.sh` runs the app on a private D-Bus session with a throwaway
settings backend and a session agent of its own, drives its actions over
`org.gtk.Actions`, and fails if anything warns. It needs a display, so it is
separate from `ci.sh`:

```sh
./build-aux/smoke.sh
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
| `crates/terminalko-config` | GSettings access and the session model, shared by every binary |
| `crates/terminalko-agent` | Owns the pseudo-terminals so sessions outlive windows |
| `crates/terminalko-proto` | The messages the two speak, and their framing |
| `crates/terminalko-ctl` | `terminalkoctl`, for looking at and steering sessions |
| `ui/*.blp` | Blueprint templates, compiled by `build.rs` |
| `data/` | GSettings schema, desktop entry, AppStream metainfo, icons, man pages |
| `docs/spec/` | Behaviour specs written before implementation (see `CONTRIBUTING.md`) |
| `build-aux/` | meson glue (`cargo-build.sh`, `cargo-test.sh`), `ci.sh`, `smoke.sh` |
| `build-aux/terminalko.spec` | rpm packaging, with `make-vendor-tarball.sh`, `rpm-smoke.sh`, `rpmlint.toml` |

## Packaging

An rpm is built from two source tarballs: the project, and the crates it depends
on. The second one is what makes `%build` offline, so the build is reproducible
and works in a sandboxed chroot such as koji's or COPR's.

```sh
sudo dnf install rpm-build rpmdevtools rpmlint

meson setup build
meson dist -C build --no-tests          # tarball from git HEAD
rpmdev-setuptree
cp build/meson-dist/terminalko-*.tar.xz ~/rpmbuild/SOURCES/
./build-aux/make-vendor-tarball.sh      # the crates; needs the network
rpmbuild -ba build-aux/terminalko.spec  # does not
```

`meson dist` archives **git HEAD**, so commit first or the tarball packages the
previous state of the tree. `%check` runs the data validators and the whole
workspace test suite, so a broken test fails the package.

Then check the package rather than the checkout:

```sh
./build-aux/rpm-smoke.sh                                    # newest rpm built
rpmlint --config build-aux/rpmlint.toml build-aux/terminalko.spec \
    ~/rpmbuild/RPMS/*/terminalko-*.rpm ~/rpmbuild/SRPMS/terminalko-*.rpm
```

`rpm-smoke.sh` extracts the rpm into a throwaway prefix and drives the binaries
out of it on a private D-Bus session. It is the only test that can see a
packaging mistake — a schema missing from `%files`, a desktop entry pointing at
an icon that is not shipped, the wrong application ID — because `smoke.sh` drives
`target/debug`, where every file is present whether the package ships it or not.
Everything filtered in `build-aux/rpmlint.toml` is filtered on purpose, with the
reason written next to it.

A build in a clean chroot is the remaining check; it is what proves
`BuildRequires` is complete, and it needs no network:

```sh
sudo dnf install mock && sudo usermod -aG mock "$USER"      # then log in again
mock -r fedora-44-x86_64 rebuild ~/rpmbuild/SRPMS/terminalko-*.src.rpm
```

Releasing bumps the version in the three places that have to agree —
`meson.build`, `Cargo.toml` and the spec — and `build-aux/version-check.sh`,
which `ci.sh` runs, fails the build when they disagree:

```sh
./build-aux/release.sh 0.1.1 --tag
```

Pushing a `v*` tag runs the packaging job in `.github/workflows/ci.yml`, which
builds both tarballs, builds the rpm, lints it, smoke tests it under `xvfb`, and
attaches the results to the run. That job has not run yet: no tag has been
pushed.

A COPR repository is the intended way to hand the package to anyone else, and
nothing stands in the way of one — COPR chroots build without network access,
which is exactly what the vendored tarball is for. It does not exist yet.

A Flatpak manifest does not exist yet: the agent has to reach the host to spawn
podman, toolbox and ssh, which is a design decision rather than a packaging
detail.

## Controlling sessions from a shell

```sh
terminalkoctl list                 # every session, and what it is doing
terminalkoctl start api            # by id, name, or an unambiguous prefix
terminalkoctl stop api
terminalkoctl signal api 2         # to the session's process group
```

Runtime operations only: creating, renaming and deleting sessions belong to the
window, which is the only writer of the configuration. `list` still works with no
agent running — it says so and shows what is configured.

## Configuration

There is no configuration file. Preferences and, from M2, the session tree live
in GSettings under `/me/dusansimic/terminalko/`, and the GUI is the only writer.

```sh
dconf dump /me/dusansimic/terminalko/     # inspect or back up
```

Folders and sessions are relocatable schema instances keyed by UUID, so they are
scriptable too:

```sh
gsettings get me.dusansimic.terminalko sessions
gsettings get me.dusansimic.terminalko.session:/me/dusansimic/terminalko/sessions/UUID/ name
```

## Licence

BSD-2-Clause. See `LICENSE`.

Terminalko links GTK, libadwaita and VTE, which are LGPL: they are **linked
dynamically** so that users can replace them, and no code from any GPL/LGPL
project is copied into this tree. `CONTRIBUTING.md` explains the rule and the
process for features other terminals also have; `NOTICE` records every
permissively licensed snippet that was adapted.
