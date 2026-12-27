# OnerOS DE

Native Linux desktop environment, Rust-first. The project lives in `OnerOS-DE-docs/`; so far it is documentation only, with no native code.

@OnerOS-DE-docs/SKILLS/AGENTS.md

Those rules are binding. Specs are in `OnerOS-DE-docs/docs/`; `DECISIONS.md` there says what is agreed and what is still open.

## Tooling

- Run and look at desktop components through the `oneros-nested` MCP server, never on the host display. See the `nested-session` skill.
- Test that server after changing it: `python3 .claude/mcp/oneros-nested/test_server.py`
- Agents: `designer`, `architect`, `de-engineer`, `nested-tester`, `reviewer`.
- `OnerOS-DE-docs/SKILLS/` holds the contributor rules. Claude Code skills are in `.claude/skills/`.

## Commits

Use Conventional Commits: `type(scope): description`, imperative, lower case, no final full stop, at most 72 characters. Types: `feat`, `fix`, `docs`, `refactor`, `perf`, `test`, `build`, `ci`, `chore`. Mark breaking changes with `!` and a `BREAKING CHANGE:` footer. Keep one logical change per commit.
