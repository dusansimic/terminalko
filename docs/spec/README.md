# Behaviour specs

Each file here describes one feature *before* it is implemented, per the
two-step rule in `CONTRIBUTING.md`. A spec is written from public
documentation and from observing behaviour as a user — never from reading
another project's source.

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
