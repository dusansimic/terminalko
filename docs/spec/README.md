# Behaviour specs

Each file here describes one feature *before* it is implemented, per the
two-step rule in `CONTRIBUTING.md`. A spec is written from public
documentation and from observing behaviour as a user — never from reading
another project's source.

| Spec | What it covers |
|---|---|
| `colour-palettes.md` | palettes, day and night schemes, transparency |
| `font-and-zoom.md` | the font, and the zoom ladder |
| `hyperlinks.md` | link matching, the terminal's context menu |
| `search-paste-drop.md` | searching output, the paste guard, dropping files |
| `session-model.md` | folders and sessions in GSettings, and self-repair |
| `session-sidebar.md` | the sidebar, the bell, search, overview, fullscreen |
| `session-agent.md` | pty ownership, the protocol, persistence, restarts |
| `session-types.md` | local, ssh, container and root sessions; discovery |
| `preferences.md` | application preferences, the shortcuts window |
| `command-line.md` | `terminalkoctl` |

## Work still open

Tracked as issues rather than described here, because in each case a decision
comes before the spec.

**Gaps in features that already exist**

| Issue | |
|---|---|
| [#6](https://git.d4s4.xyz/dusan/terminalko/issues/6) | manage folders: rename, recolour, delete |
| [#7](https://git.d4s4.xyz/dusan/terminalko/issues/7) | move a session to another folder |
| [#8](https://git.d4s4.xyz/dusan/terminalko/issues/8) | duplicate a session |
| [#9](https://git.d4s4.xyz/dusan/terminalko/issues/9) | create a session in a chosen folder |
| [#21](https://git.d4s4.xyz/dusan/terminalko/issues/21) | say that persistence stops at logout |

**Decisions waiting**

| Issue | |
|---|---|
| [#4](https://git.d4s4.xyz/dusan/terminalko/issues/4) | transparency: finish it or remove it |
| [#10](https://git.d4s4.xyz/dusan/terminalko/issues/10) | per-session icon: wanted or not |
| [#17](https://git.d4s4.xyz/dusan/terminalko/issues/17) | measure the sidebar rebuild before changing it |

**Larger pieces**

| Issue | |
|---|---|
| [#1](https://git.d4s4.xyz/dusan/terminalko/issues/1) | drag-reorder in the sidebar, which needs a hand-built list |
| [#2](https://git.d4s4.xyz/dusan/terminalko/issues/2) | export and import the session tree |
| [#3](https://git.d4s4.xyz/dusan/terminalko/issues/3) | i18n scaffolding and marking strings |
| [#5](https://git.d4s4.xyz/dusan/terminalko/issues/5) | Flatpak, and where the agent runs in a sandbox |
| [#14](https://git.d4s4.xyz/dusan/terminalko/issues/14) | accessibility pass with a screen reader |
| [#15](https://git.d4s4.xyz/dusan/terminalko/issues/15) | man pages and `--help` for every binary |
| [#16](https://git.d4s4.xyz/dusan/terminalko/issues/16) | `terminalkoctl list --json` |
| [#18](https://git.d4s4.xyz/dusan/terminalko/issues/18) | socket-activate the agent |
| [#20](https://git.d4s4.xyz/dusan/terminalko/issues/20) | set up a CI runner |

**Speculative, nobody has asked for these**

| Issue | |
|---|---|
| [#11](https://git.d4s4.xyz/dusan/terminalko/issues/11) | session templates with variables |
| [#12](https://git.d4s4.xyz/dusan/terminalko/issues/12) | quake-style drop-down window |
| [#13](https://git.d4s4.xyz/dusan/terminalko/issues/13) | evaluate libghostty-vt as the terminal core |
| [#19](https://git.d4s4.xyz/dusan/terminalko/issues/19) | abduco nesting, if the agent ever dies on anyone |
