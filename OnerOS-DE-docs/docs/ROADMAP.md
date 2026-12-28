# Roadmap and Implementation Status

OnerOS DE is in early development. The lists of priorities say what is wanted; the status table says what exists.

## Status on 2026-12-28

Tested on x86_64 in nested X11 sessions only.

| Area | Status | Missing |
|---|---|---|
| Session manager | Done for X11 | Readiness for Wayland, a default session file |
| Window manager | Done for X11 | Tiling, configurable shortcuts |
| Panel, dock, start menu, search | Works in the layout `oneros-2026` | The other two layouts, a panel on every monitor, real status icons, screen readers |
| Wallpaper and settings | Works | A dialog for own colours and pictures |
| Desktop icons | First version | Moving, renaming, deleting, keyboard |
| Quick actions | Works | Lists of networks and devices, media, events over D-Bus; most of it untried on a real computer |
| Calendar | Works | Editing events, repeated events, other time zones |
| File manager | Works | See the next steps |
| Task manager | Works | Icons of applications |
| Log viewer | Works | Searches only the newest 2000 entries |
| Look of GTK and Qt applications | Works | Qt 5 untried |
| Lock screen | Works on X11 | Trying a real account and real sleep; turning monitors off |
| Notifications | Designed | All code |
| Displays | Works on X11 with imitated monitors | Trying real monitors, a scale for each one |
| Wayland session | Prototype W1 only | The compositor and all components |
| ARM64, x86, ARMHF | Cross builds defined | Builds of the whole project, tests on hardware |
| Real hardware | Not tried | A login session, sleep, legacy computers |
| Packages and installation | Not started | Licence, session entry, PAM file |

## Next steps

Asked for on 2026-12-28 and still to do:

- **`make run` over the whole screen**, with all keys going to the nested session until "Quit".
- **Task manager:** columns whose width can be changed.
- **Panel and dock on other monitors**, each with its own setting.
- **Icons of applications** in "Otwórz w innej aplikacji" and in the default applications.
- **Text fields everywhere** with cursor, selection and a menu (cut, copy, paste, select all), except on the lock screen.
- **Lock screen:** another desktop environment can be chosen in the lower right corner, off by default.
- **Action center:** buttons with a little more glass, and a music player below the clock.

Everything else has a first version. What was not tried yet is named in the documents of each part: real monitors, real drives, the real polkit and real sleep among others.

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
5. Minimal visible desktop surface. **Done** for X11, see [PANEL-AND-DOCK.md](PANEL-AND-DOCK.md).
6. Window operations and basic application launching. **Done** for X11, see [WINDOW-MANAGER.md](WINDOW-MANAGER.md).
7. Initial low-resource measurements. **Partly:** memory and wakeups on x86_64; nothing on old hardware.
8. Lock screen for X11, see [LOCK-SCREEN.md](LOCK-SCREEN.md).
