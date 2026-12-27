# Development Workflow

## 1. Nested development session — P0

A developer must be able to run and test OnerOS DE inside a regular window without logging out of or replacing the host desktop session.

This is a P0 workflow requirement and must be considered from the beginning.

The nested session should allow testing of the desktop shell and background, compositor/window-management behavior to the extent supported by the nested backend, panel and dock, launcher and system surfaces, and test applications/window interactions.

It should support fast restart, accessible logs and isolation from host applications.

## 2. Possible implementation approaches

Depending on the chosen compositor and host capabilities:
- Nested Wayland backend.
- Nested X11 backend.
- Virtual or headless output for automated tests.
- Dedicated debug/development mode.

Do not assume one nested mode perfectly reproduces a real login session. Document differences and retain integration tests on real sessions when required.

## 3. Developer command

A future convenience entry point should be provided, for example:

```sh
./scripts/dev-run.sh
```

The script should build or reuse the latest development binaries, launch the nested session, expose logs and return a useful exit status. Its exact behavior should be documented when implemented.

## 4. Testing expectations

At minimum, test startup and clean shutdown, idle resource usage, window open/close/move/resize, focus and workspace changes, panel/dock restart, service disconnect and recovery, display changes and suspend/resume where supported, reduced-motion and effects-disabled modes, and nested session isolation.

## 5. Development safety

- Never terminate or manipulate the host desktop session as part of the normal development loop.
- Avoid tests that can close or disrupt host applications.
- Keep test configuration and runtime state separate from the user's real desktop configuration.
- Make destructive or host-level actions explicit and opt-in.
