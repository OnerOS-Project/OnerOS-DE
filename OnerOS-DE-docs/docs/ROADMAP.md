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

Asked for on 2026-12-28, in no agreed order. Panel and dock that hide and the choice of the icon theme are done, and so are layouts, pinned folders and mounting in the file manager, dragging windows to workspaces, Glass in our applications, refreshing the session, and actions in Finder.

- **Default applications:** ours registered with `xdg-open`, a page in the settings to choose others, and "Otwórz w innej aplikacji" in the menu of files and folders where there are others.
- **Displays:** Win+P and the settings choose between only the first screen, the same, extended and only the second; saved arrangements are easier to load.
- **Shortcuts as on Windows:** show the desktop, minimise all, maximise, restore. Ctrl+Alt+Shift+End also minimises applications that fill the screen.
- **Icons:** the theme first for applications only; our own applications keep their icons unless the settings say otherwise.
- **Desktop:** drag icons anywhere, with snapping to a grid as a setting; rename files, also their extension.
- **File manager:** a cursor in the field with the path that can be placed, a double click selects all of it; ask before deleting.
- **Animations:** changing pages in the settings, pointing at the dock.
- **Screensaver** with a button to try it; it goes away when the pointer moves.
- **Dialog for the administrator's password** when something needs it (a polkit agent).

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
