# Behaviour specs

Each file here describes one feature *before* it is implemented, per the
two-step rule in `CONTRIBUTING.md`. A spec is written from public
documentation and from observing behaviour as a user — never from reading
another project's source.

| Spec | What it covers |
|---|---|
| `colour-palettes.md` | palettes, day and night schemes |
| `font-and-zoom.md` | the font, and the zoom ladder |
| `hyperlinks.md` | link matching, the terminal's context menu |
| `scrolling.md` | who scrolls the terminal, trackpad and wheel, kinetic glide |
| `search-paste-drop.md` | searching output, the paste guard, dropping files |
| `workspaces.md` | workspaces and their tabs: sidebar, storage, shells, bell, fullscreen |
| `preferences.md` | application preferences, the shortcuts window |

## Work still open

Tracked as issues rather than described here, because in each case a decision
comes before the spec.

**Decisions waiting**

| Issue | |
|---|---|
| [#17](https://github.com/dusansimic/terminalko/issues/17) | measure the sidebar rebuild before changing it |

**Larger pieces**

| Issue | |
|---|---|
| [#1](https://github.com/dusansimic/terminalko/issues/1) | drag-reorder of workspaces in the sidebar |
| [#2](https://github.com/dusansimic/terminalko/issues/2) | export and import workspaces |
| [#3](https://github.com/dusansimic/terminalko/issues/3) | i18n scaffolding and marking strings |
| [#5](https://github.com/dusansimic/terminalko/issues/5) | Flatpak packaging |
| [#14](https://github.com/dusansimic/terminalko/issues/14) | accessibility pass with a screen reader |
| [#15](https://github.com/dusansimic/terminalko/issues/15) | man pages and `--help` for every binary |

**Speculative, nobody has asked for these**

| Issue | |
|---|---|
| [#11](https://github.com/dusansimic/terminalko/issues/11) | workspace templates |
| [#12](https://github.com/dusansimic/terminalko/issues/12) | quake-style drop-down window |
| [#13](https://github.com/dusansimic/terminalko/issues/13) | evaluate libghostty-vt as the terminal core |
