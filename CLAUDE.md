# OnerOS DE

Native Linux desktop environment, Rust-first. Specifications are in `OnerOS-DE-docs/`, Rust crates in `crates/`. `oneros-session`, `oneros-wm`, `oneros-panel` (panel, dock, start menu), `oneros-wallpaper`, `oneros-lock`, `oneros-files`, `oneros-logs` and `oneros-tasks` and `oneros-rescue` and `oneros-agent` work, all but the first on X11 only; the Wayland compositor is still a prototype in `prototypes/`.

@OnerOS-DE-docs/SKILLS/AGENTS.md

Those rules are binding. Specs are in `OnerOS-DE-docs/docs/`; `DECISIONS.md` there says what is agreed and what is still open.

## Tooling

- Run commands in the dev shell: `nix develop --command make check`. `make help` lists the rest. Run `make check` before every commit, and `make test-run` after changing the session or window manager.
- Never run two `rustup` commands at once; that can corrupt the toolchain.
- Run and look at desktop components through the `oneros-nested` MCP server, never on the host display. See the `nested-session` skill.
- Test that server after changing it: `python3 .claude/mcp/oneros-nested/test_server.py`
- Agents: `designer`, `architect`, `de-engineer`, `nested-tester`, `reviewer`.
- `OnerOS-DE-docs/SKILLS/` holds the contributor rules. Claude Code skills are in `.claude/skills/`.

## Commits

Use Conventional Commits: `type(scope): description`, imperative, lower case, no final full stop, at most 72 characters. Types: `feat`, `fix`, `docs`, `refactor`, `perf`, `test`, `build`, `ci`, `chore`. Mark breaking changes with `!` and a `BREAKING CHANGE:` footer. Keep one logical change per commit.
