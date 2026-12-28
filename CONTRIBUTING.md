# Contributing

OnerOS DE is at an early stage, and both reports and changes are welcome.

- The rules for code, dependencies and documentation are in [AGENTS.md](OnerOS-DE-docs/SKILLS/AGENTS.md). They apply to people and to coding agents. What has been agreed is in [DECISIONS.md](OnerOS-DE-docs/docs/DECISIONS.md).
- Run `nix develop --command make check` before every commit, `make test-run` after changing the session or window manager, and `make licences` after changing dependencies. Without Nix, see the [README](README.md).
- Try changes with `make run`, in a window of your own desktop. Say what you tried and what you did not.
- Commits follow [Conventional Commits](https://www.conventionalcommits.org): `type(scope): description`, at most 72 characters, one logical change each.
- Documentation and commits are in English. The interface speaks Polish so far.

Contributions are made under the licence of the project, the GNU General Public License, version 3 only.

A mistake that lets someone past the lock screen or run programs unasked should not be described in public before it is fixed: contact the maintainers privately first.
