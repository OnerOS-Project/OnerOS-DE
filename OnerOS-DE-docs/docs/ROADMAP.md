# Roadmap and Implementation Status

OnerOS DE is in early development. The lists of priorities say what is wanted; the status table says what exists.

## Status on 2026-12-28

Tested on x86_64 in nested X11 sessions only.

| Area | Status | Missing |
|---|---|---|
| Session manager | Done for X11 | Readiness for Wayland, a default session file |
| Window manager | Done for X11 | Tiling, configurable shortcuts |
| Panel, dock, start menu, search | Works in the layout `oneros-2026` | The other two layouts, real status icons, screen readers |
| Wallpaper and settings | Works | A dialog for own colours and pictures |
| Desktop icons | First version | Selecting several, deleting files, keyboard |
| Quick actions | Works | Lists of networks and devices, events over D-Bus; the music player tried with mpv only; most of it untried on a real computer |
| Calendar | Works | Editing events, repeated events, other time zones |
| File manager | Works | See the next steps |
| Task manager | Works | Icons of applications |
| Log viewer | Works | Searches only the newest 2000 entries |
| Look of GTK and Qt applications | Works | Qt 5 untried |
| Lock screen | Works on X11 | Trying real sleep and the change to another desktop; turning monitors off |
| Password dialog | First version | Trying the real polkit |
| Restart of a hanging shell | First version | Trying games that take the whole screen by themselves |
| Icons of programs (tray) | Works | Trying it with everyday programs; the old protocol XEmbed is left out |
| Notifications | Works | Trying it with everyday programs, silence during films and games |
| Displays | Works on X11 with imitated monitors | Trying real monitors, a scale for each one |
| Wayland session | Prototype W1 only | The compositor and all components |
| ARM64, x86, ARMHF | Cross builds defined | Builds of the whole project, tests on hardware |
| Real hardware | Not tried; login works in a virtual machine | Sleep, drivers, legacy computers |
| Packages and installation | Scripts, NixOS module | Trying other distributions, ready packages with the licence texts of the crates, autostart |

## Next steps

Everything asked for up to 2026-12-28 has a first version. What was not tried yet is named in the documents of each part: real monitors, real drives, the real polkit and real sleep among others.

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
