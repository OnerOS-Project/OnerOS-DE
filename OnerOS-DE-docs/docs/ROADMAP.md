# Roadmap and Implementation Status

OnerOS DE is in early planning/foundation development. This roadmap records priorities, not completed functionality.

## P0 — Foundation requirements

- Native Rust-first architecture with limited C integration.
- Cargo + GNU Make build workflow and target-appropriate linker.
- Wayland and X11 considered from the start, with backend-specific implementations.
- Nested development/testing session inside a window, without logging out of the host desktop.
- Stable process boundaries and recovery strategy.
- Low idle CPU and memory use.
- x86_64 and ARM64 as initial platform target goals.
- Floating window behavior as the initial default.
- Reliable configuration and logging foundations.

## P1 — Additional platform and desktop capabilities

- x86 32-bit and ARMHF target work.
- Top panel and dock.
- Desktop background and wallpaper.
- Launcher and application switcher.
- Optional tiling.
- Notifications and control center.
- Multi-monitor and scaling support.
- Themes and personalization.
- Audio, network, brightness and power integration.

## P2 — Future goals

- Compatibility with older Pentium generations, if toolchain and dependency constraints permit.
- Advanced visual effects.
- Additional customization and extension mechanisms.
- Further legacy hardware targets.

## Status rules

A roadmap item is not implemented merely because it appears here. Mark a feature implemented only after code exists and relevant tests have passed. For platform support, record actual hardware or emulator validation and the tested backend.

## Suggested first milestones

1. Toolchain and repository skeleton. **Done** for x86_64; cross builds are defined but untested.
2. Minimal process/session prototype. **Done:** `oneros-session`, see [SESSION.md](SESSION.md). Not yet ready for Wayland.
3. Nested window-based development runner. **Done** for X11: `make run`.
4. Backend feasibility prototypes for Wayland and X11. **Done**, see [DISPLAY-BACKENDS.md](DISPLAY-BACKENDS.md). Not tried on a real screen.
5. Minimal visible desktop surface.
6. Window operations and basic application launching. Window operations are **done** for X11, see [WINDOW-MANAGER.md](WINDOW-MANAGER.md).
7. Initial low-resource measurements.
