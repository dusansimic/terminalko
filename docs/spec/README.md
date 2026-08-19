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

Tracked as issues rather than described here, because the decision comes before
the spec:

| Issue | |
|---|---|
| [#1](https://git.d4s4.xyz/dusan/terminalko/issues/1) | drag-reorder in the sidebar (needs a hand-built list) |
| [#2](https://git.d4s4.xyz/dusan/terminalko/issues/2) | export and import the session tree |
| [#3](https://git.d4s4.xyz/dusan/terminalko/issues/3) | i18n scaffolding and marking strings |
| [#4](https://git.d4s4.xyz/dusan/terminalko/issues/4) | background transparency: finish it or remove it |
| [#5](https://git.d4s4.xyz/dusan/terminalko/issues/5) | Flatpak, and where the agent runs inside a sandbox |

Template:

```markdown
# <Feature>

## User-visible behaviour
What the user does, what happens. Include the boring cases.

## Mechanism
Which documented API produces this. Cite the docs (VTE / GTK / libadwaita /
man pages / XTerm ctlseqs) with links.

## Edge cases
The awkward ones. This section is why the file exists.

## Settings
Which GSettings keys are involved.

## References
Public documentation URLs only.
```
