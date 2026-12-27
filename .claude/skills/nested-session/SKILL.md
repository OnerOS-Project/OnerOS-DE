---
name: nested-session
description: Run, screenshot, click through and debug OnerOS DE components in an isolated nested X session using the oneros-nested MCP server. Use whenever a panel, dock, launcher, window manager, compositor or any other GUI component needs to be started, seen or tested, or when checking crash recovery.
---

# Nested session

DEVELOPMENT.md makes nested testing P0: never test on the host display, and never kill or reconfigure host desktop processes.

## Loop

1. Build with Bash. Inside the session `HOME` is empty, so cargo does not work there.
2. `session_start`. Default to `headless`. Use `window` only when the user wants to watch, because it opens a window on their desktop.
3. `run` the built binary with an `argv` list and a `name`. Check `exit_code` and `log` in the result.
4. `session_status` for window geometry, `screenshot` to look, `pointer` and `keyboard` to interact. Take coordinates from the geometry or a fresh screenshot.
5. Screenshot again after acting. An `ok` from an input tool means the event was sent, not that the UI responded.
6. Read the `logs` you need, then `session_stop`, which deletes logs and state.

## Failure paths

- **Crash:** `terminate` with `kill: true`, then check that unrelated components survive, that a supervisor restarts the component, and that repeated crashes stop at a bound instead of looping.
- **Low resolution:** start at 800x600 and at 1024x768.
- **No acceleration:** Xvfb is already software-rendered. For Mesa, also pass `LIBGL_ALWAYS_SOFTWARE=1` through `env`.

## What this does not prove

- The outer server is X11. An X11 window manager can be tested directly; a Wayland compositor only through an X11-nested backend, and its clients must be started with that compositor's `WAYLAND_DISPLAY`.
- No real DRM/KMS, libinput, seat handling, suspend/resume or GPU behaviour.
- State is separated, but this is not a security sandbox: programs run as the user and can reach their files by absolute path. Do not run untrusted code in it.
- Report results as "nested X11, software rendering", not as support for a real session.
