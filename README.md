# Terminalko

A terminal emulator organised around **workspaces**. A workspace is a name, a
description, a default directory and a colour, kept in a vertical sidebar; each
one owns its own tabs, which are plain local shells. Workspaces are remembered,
tabs are not.

Built on [VTE](https://gitlab.gnome.org/GNOME/vte) with GTK 4 and libadwaita.

## Status

**0.2 reworks the application around workspaces and tabs.** The earlier
session model (folders, ssh/container/root sessions, a background agent that kept
shells alive, `terminalkoctl`) is gone: it solved a larger problem than the
terminal needed. A workspace now groups the tabs for one piece of work, shows its
colour as a stripe down the sidebar and the terminal, and starts new tabs in its
directory. The shell is spawned by the window itself, through VTE.

The terminal underneath is unchanged: four colour palettes with day/night schemes
following the desktop preference, zoom, link recognition with a context menu,
per-tab output search, a paste guard, drag-and-drop of files and text, and a bell
that marks the tab and its workspace. Closing a tab with something still running
asks first.

An rpm builds offline from vendored crates, runs the whole test suite in
`%check`, and is smoke tested by driving the binary out of the package itself
(see below). Remaining work is tracked as issues: drag-reorder of workspaces,
export/import, i18n, and a Flatpak manifest.

Specified and implemented, see `docs/spec/`: workspaces and tabs, colour palettes,
font and zoom, hyperlinks, scrolling, search/paste/drop, preferences.

| Keys | |
|---|---|
| `Ctrl+Shift+C` / `V` / `A` | copy, paste, select all |
| `Ctrl+Shift+F` | find in output (`Ctrl+Shift+G` / `H` for next / previous) |
| `Ctrl` `+` / `-` / `0` | zoom in, out, reset |
| `Ctrl+Shift+N` | new workspace |
| `Ctrl+Shift+T` / `W` | new tab, close tab |
| `Ctrl+Shift+O` | show all tabs |
| `Ctrl+Shift+,` | workspace settings |
| `Ctrl+1`…`Ctrl+9` | jump to a workspace by position |
| `Alt+Up` / `Alt+Down` | previous / next workspace |
| `Ctrl+Tab` / `Ctrl+Shift+Tab`, `Ctrl+Page Up` / `Page Down` | previous / next tab |
| `Alt+1`…`Alt+9` | jump to a tab by position |
| `F9` | show or hide the sidebar |
| `F11` | fullscreen |
| `Ctrl+,` | application preferences |
| `Ctrl+Shift+?` | keyboard shortcuts |
| `Ctrl+Shift+Q` | quit |
| `Ctrl`-click | open the link under the pointer |

Right-clicking a workspace opens its menu: New Tab, Workspace Settings…, Move Up,
Move Down and Remove Workspace…. The **＋** button at the top left creates a
workspace, and its arrow offers New Tab as well.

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
settings backend, drives its actions over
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
| `crates/terminalko` | GUI binary: application, window, terminal widget |
| `crates/terminalko-config` | GSettings access and the workspace model |
| `ui/*.blp` | Blueprint templates, compiled by `build.rs` |
| `data/` | GSettings schemas, desktop entry, AppStream metainfo, icons, man pages |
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

`rpm-smoke.sh` extracts the rpm into a throwaway prefix and drives the binary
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

`.github/workflows/release.yml` does the packaging in CI. It first builds the
source tarballs and the SRPM on Fedora 44, failing if the version in the three
places disagrees or if a tag does not equal that version. It then rebuilds the
SRPM in a fresh container on each of Fedora 44 and 45 (x86_64): `dnf builddep`
from the SRPM proves `BuildRequires` is complete, `rpmbuild --rebuild` builds
and tests it, and the result is linted, smoke tested under `xvfb` and installed
with `dnf`. Pushing a `v*` tag runs all of that and then publishes a GitHub
Release holding the two source tarballs, the SRPM, both binary rpms and
`SHA256SUMS`; debuginfo packages stay as workflow artifacts. Running the
workflow by hand (`workflow_dispatch`) is a dry run: the same builds and
checks, but no release. Pull requests that touch packaging files build and test
only.

To install a release, download the rpm for your Fedora version from the
[GitHub Release](https://github.com/dusansimic/terminalko/releases) and run:

```sh
sudo dnf install ./terminalko-*.fc$(rpm -E %fedora).x86_64.rpm
```

A COPR repository is the intended way to hand the package to anyone else, and
nothing stands in the way of one — COPR chroots build without network access,
which is exactly what the vendored tarball is for. It does not exist yet.

A Flatpak manifest does not exist yet. Nothing blocks it any more; it is
packaging work.

## Configuration

There is no configuration file. Preferences and the workspaces live in GSettings
under `/me/dusansimic/terminalko/`, and the GUI is the only writer.

```sh
dconf dump /me/dusansimic/terminalko/     # inspect or back up
```

Each workspace is an instance of a relocatable schema, keyed by UUID, so they are
scriptable too:

```sh
gsettings get me.dusansimic.terminalko workspaces
gsettings get me.dusansimic.terminalko.workspace:/me/dusansimic/terminalko/workspaces/UUID/ name
```

The `workspaces` list is the index and the order; the instance's keys are `name`,
`description`, `cwd` and `colour`. Tabs are not stored.

## Upgrading from 0.1

0.2 does not migrate the session tree: a first run creates a *Home* workspace. The
old keys are harmless and never read, but they can be removed:

```sh
dconf reset -f /me/dusansimic/terminalko/sessions/
dconf reset -f /me/dusansimic/terminalko/folders/
for k in folders sessions scratch-sessions last-selected agent-idle-timeout sidebar-width; do
    dconf reset /me/dusansimic/terminalko/$k
done
```

Do **not** run `dconf reset -f /me/dusansimic/terminalko/`: that also wipes the
preferences and the new workspaces.

## Licence

BSD-2-Clause. See `LICENSE`.

Terminalko links GTK, libadwaita and VTE, which are LGPL: they are **linked
dynamically** so that users can replace them, and no code from any GPL/LGPL
project is copied into this tree. `CONTRIBUTING.md` explains the rule and the
process for features other terminals also have; `NOTICE` records every
permissively licensed snippet that was adapted.
