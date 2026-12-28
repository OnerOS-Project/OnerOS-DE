# Architecture Decision Record

This file records currently agreed project direction. Update it when a decision changes.

## Agreed decisions

| ID | Topic | Decision |
|---|---|---|
| D-001 | Primary language | Rust |
| D-002 | C integration | C is allowed when required; C++ is not planned |
| D-003 | Display targets | Wayland and X11 from the beginning |
| D-004 | Wayland compositor | Smithay, with a software rendering path that needs no OpenGL |
| D-005 | Window model | Floating by default; optional tiling |
| D-006 | Default layout | Top panel + dock |
| D-007 | Hardware philosophy | Very old and low-resource computers are a priority |
| D-008 | Initial CPU target goals | x86_64 and ARM64 |
| D-009 | Additional CPU target goals | x86 32-bit and ARMHF |
| D-010 | Older Pentium | Future goal if feasible; not required for initial release |
| D-011 | Build orchestration | Cargo + GNU Make |
| D-012 | Linker | Target toolchain linker, typically ld |
| D-013 | Process model | Separate processes for major components where isolation justifies overhead |
| D-014 | Development workflow | Nested/windowed development session is P0; no host logout required |
| D-015 | Default accent color | Green `#47b895`, matching the Web Preview |
| D-016 | X11 window manager | Our own, built on `x11rb`, running as a separate process |
| D-017 | Panel and dock layouts | "OnerOS 2026" by default; attached centred dock and full-width taskbar as options |
| D-018 | Drawing of shell components | On the CPU with `tiny-skia` (shapes) and `cosmic-text` (text) |
| D-019 | Glass style | Optional; opaque surfaces stay the default |
| D-020 | Personal appearance | Users choose the accent colour and the amount of Glass; green stays the default |
| D-021 | Default wallpaper | `lake-sunset`; `graphite`, one colour, in the Legacy profile |
| D-022 | Shell processes | Panel, dock, start menu, search, quick actions and desktop icons in one process; the wallpaper in another |
| D-023 | Session supervision | Our own session manager with a simple session file and limited restarts |
| D-024 | Messages on X11 | Properties and client messages on the root window, for the appearance and the wallpaper |
| D-025 | Starting applications | The window manager starts them, on request of the panel |
| D-026 | Window frames | Large, small, or none, which removes only the coloured line |
| D-027 | Shortcuts and workspaces | A fixed set of shortcuts and four workspaces for now |
| D-028 | File search | Without an index, in a thread that lives only during a search |
| D-029 | Desktop icons | Files of the desktop folder, SVG through `resvg`, and only trusted `.desktop` files start programs |
| D-030 | Look of applications | Generated GTK and Qt settings with our colours; no style plugin of our own |
| D-031 | Lock screen | Our own program `oneros-lock` on `x11rb` and the shell's drawing code, passwords checked by PAM; X11 first |
| D-032 | PAM library | `nonstick` |
| D-033 | Search field | The field in the panel is the only one; the start menu only filters applications |
| D-034 | Icons of applications | Papirus-Dark where it is installed and the user chose no other theme |
| D-035 | Switching windows | Alt+Tab goes through applications, Super+Tab through the windows of one, Ctrl+Alt+Tab or Alt+Super+Tab shows all windows |
| D-036 | Snapping windows | Super with the arrow keys and dragging to an edge; can be turned off |
| D-037 | Exchange rates | From the National Bank of Poland (NBP), for now. Not implemented |
| D-038 | Settings | One window of our own with pages, inside the panel's process; it replaces Personalization |
| D-039 | Start menu | Categories in one row that scrolls; account and power behind two buttons, with a question |
| D-040 | Content of windows | The server keeps it for all windows but fullscreen ones; no compositing manager |
| D-041 | Calendar | A window of the shell process; events in an iCalendar file |
| D-042 | Shared UI code | A small library of our own, `oneros-ui`; no toolkit |
| D-043 | Asking for passwords | `oneros-agent`, a process of its own as the agent of polkit |
| D-044 | Drives | Mounted through `udisksctl`; the list from the files of udev |
| D-045 | Icons of themes | `oneros-icons`, drawn with `resvg` |
| D-046 | Glass in applications | From the blurred wallpaper |
| D-047 | Scale and resolutions | One scale for the whole desktop; own resolutions through RandR |
| D-048 | Default applications | The files of freedesktop.org, for OnerOS only |
| D-049 | `nix` in `oneros-core` | To rename files without overwriting others |
| D-050 | Dock and workspaces | Running applications of the current workspace only; a setting adds the others |
| D-051 | Growing icons of the dock | Settings of their own: on or off, size and time |
| D-052 | Several monitors | Panel and dock on the main one; settings add either to all others |
| D-053 | Text fields | One common field with selection and a menu; passwords can be pasted, not copied |
| D-054 | Another desktop from the lock screen | Off by default; two questions, then the password |
| D-055 | Quick actions | Through `wpctl`, `nmcli` and `systemctl` where they exist |
| D-056 | Construction of the lock screen | A guard that alone can unlock, a process that draws, one that checks passwords |
| D-057 | Rescue | `oneros-rescue`, a process of its own for the shortcut that restarts a shell that hangs |
| D-058 | Our applications | Each a process of its own, on one shared window layer, without a toolkit |
| D-059 | Music player | MPRIS, from a thread that lives while the action center is open |
| D-060 | D-Bus | `rustbus`, on threads |
| D-061 | Changing to another desktop | The choice goes to AccountsService, then the session ends |
| D-062 | Screensaver | A state of the lock screen |
| D-063 | Monitors | Arranged by the settings through RandR, confirmed within 15 seconds, remembered for each set |
| D-064 | Hiding panel and dock | Never, always, or only from windows, each with its own setting |
| D-068 | Card for volume and light | In the middle of the screen, for the keys that change them |
| D-069 | Sound and Bluetooth | Outputs, inputs, programs and devices with pairing in the settings |

### D-015: Default accent color (2026-12-27)

**Context:** The documentation named a blue accent, while the Web Preview used green. The blue was only an example.
**Decision:** The default accent is green, `#47b895`. Users may still choose another accent.
**Alternatives:** A blue accent; rejected because it would diverge from the existing visual identity.
**Consequences:** White text on this accent has a contrast of only 2.45:1, so text and icons placed on it must be dark (`#181818` gives 7.24:1). The accent itself is readable on the dark surfaces, from 5.15:1 on `#333333` to 7.24:1 on `#181818`.

### D-004: Smithay as the Wayland compositor library (2026-12-27)

**Context:** Smithay was a candidate. Its own nested backends need EGL or DRI3, which conflicts with D-007 and D-014.
**Decision:** Build the compositor on Smithay. Rendering without OpenGL must always work, nested and on real screens.
**Alternatives:** wlroots (Rust bindings abandoned, large unsafe layer), River (GPL-3.0, Zig, outside our control), labwc (little control over behaviour). See [DISPLAY-BACKENDS.md](DISPLAY-BACKENDS.md).
**Consequences:** We maintain our own nested backend, as shown by prototype W1. Smithay's API changes between releases, so upgrades cost work.

### D-016: Own X11 window manager on x11rb (2026-12-27)

**Context:** D-003 requires X11 from the beginning, and the implementation model was open.
**Decision:** Write our own window manager with `x11rb`, as a separate process and without a compositing manager by default.
**Alternatives:** Openbox (little control over behaviour), `penrose` (tiling-oriented, small user base).
**Consequences:** We implement ICCCM and EWMH ourselves. Applications survive a crash of the window manager, as shown by prototype X1. Only pure logic is shared with the Wayland side.

### D-017: Panel and dock layouts (2026-12-27)

**Context:** D-006 fixed a top panel and a dock, but not their form.
**Decision:** The default is a layout modelled on "OnerOS 2026" from the Web Preview, with a floating dock and a search field in the panel. Users can choose a centred dock attached to the bottom edge or a full-width taskbar.
**Alternatives:** A single layout; rejected in favour of user choice.
**Consequences:** Components must take their arrangement from a setting, and each layout has to work at 800x600 and without effects. See [PANEL-AND-DOCK.md](PANEL-AND-DOCK.md).

### D-018: Drawing with tiny-skia and cosmic-text (2026-12-27)

**Context:** Panel, dock, menus and window titles need scalable text and icons without OpenGL, on both backends.
**Decision:** Draw on the CPU with `tiny-skia` and `cosmic-text`.
**Alternatives:** GTK (ready-made controls and accessibility, but a large C dependency; its cost was not measured), Qt (C++, conflicts with D-002).
**Consequences:** We build controls and screen reader support ourselves. Prototype P1 used 4 MB on x86_64; see [PANEL-AND-DOCK.md](PANEL-AND-DOCK.md).

### D-019: Optional glass style (2026-12-27)

**Context:** The reference design for the action center uses blurred, translucent surfaces. D-007 puts old hardware first.
**Decision:** Offer a "Glass" style as an option. Opaque surfaces stay the default, and both use the same layout.
**Alternatives:** Glass only; rejected because of its cost. No glass; rejected because users should have the choice.
**Consequences:** Components take surface colours from the style. Glass must stay readable on any wallpaper. See [ACTION-CENTER.md](ACTION-CENTER.md).

### D-020: Accent colour and amount of Glass (2026-12-27)

**Context:** D-015 allows other accents and D-019 adds Glass, but neither says how users set them.
**Decision:** Personalization has a "Main accent" section and an amount of Glass in percent. Green `#47b895` stays the default accent.
**Alternatives:** A fixed accent and one fixed Glass strength; rejected because users should have the choice.
**Consequences:** Components never hard-code the accent or the opacity. Both are limited so that text stays readable; see [ACTION-CENTER.md](ACTION-CENTER.md) and [WALLPAPERS.md](WALLPAPERS.md).

### D-021: Default wallpaper (2026-12-27)

**Context:** Six wallpapers are supplied, and one has to be shown first.
**Decision:** `lake-sunset` is the default. The Legacy profile uses `graphite`.
**Alternatives:** One default for all profiles; rejected because a picture takes 1.8 MiB at 800 by 600, and one colour takes none.
**Consequences:** Text on shell surfaces must stay readable over both. See [WALLPAPERS.md](WALLPAPERS.md).

### D-022: Processes of the shell (2026-12-28)

**Context:** D-013 asks for separate processes only where isolation is worth its cost.
**Decision:** Panel, dock, start menu, search, quick actions and desktop icons share `oneros-panel`. The wallpaper is `oneros-wallpaper`.
**Alternatives:** One process per part; rejected because each would load the fonts and connect to the display again.
**Consequences:** If the panel crashes, all its parts return together. See [PANEL-AND-DOCK.md](PANEL-AND-DOCK.md) and [WALLPAPERS.md](WALLPAPERS.md).

### D-023: Session supervision (2026-12-28)

**Context:** Components must come back after a crash without endless restarts, also where there is no systemd.
**Decision:** `oneros-session` starts the components listed in a session file, restarts them after growing delays and gives up after the sixth failure within 60 seconds.
**Alternatives:** systemd user services; they would tie the desktop to systemd.
**Consequences:** A critical component that is gone for good ends the session; on X11 that is the window manager. Wayland still needs a way to report readiness. See [SESSION.md](SESSION.md).

### D-024: Messages between components on X11 (2026-12-28)

**Context:** Window manager, panel and wallpaper must learn of a new appearance at once and without polling.
**Decision:** They use the X server: the client message `_ONEROS_APPEARANCE_CHANGED` and the property `_ONEROS_WALLPAPER`.
**Alternatives:** A private socket or D-Bus; both would add connections that these few messages do not need.
**Consequences:** Every X11 client can send and read them, so nothing secret and no permission may depend on them. Wayland needs another way. See [PANEL-AND-DOCK.md](PANEL-AND-DOCK.md) and [WALLPAPERS.md](WALLPAPERS.md).

### D-025: The window manager starts applications (2026-12-28)

**Context:** Applications started by the panel were its children, which looked wrong and tied them to it.
**Decision:** The panel asks the window manager through `_ONEROS_LAUNCH`, and the window manager starts them, never through a shell.
**Alternatives:** The panel starts them itself; kept only for window managers without this request.
**Consequences:** Applications survive a crash of the panel or window manager. See [WINDOW-MANAGER.md](WINDOW-MANAGER.md).

### D-026: Window frames (2026-12-28)

**Context:** Users want to choose how prominent frames are.
**Decision:** `large` is the default, `small` is thinner, and `none` removes only the coloured line. Title bar, buttons and round corners always stay.
**Alternatives:** `none` without a title bar; tried and rejected.
**Consequences:** With `none`, only the brightness of the title marks the active window. See [WINDOW-MANAGER.md](WINDOW-MANAGER.md).

### D-027: Shortcuts and workspaces (2026-12-28)

**Context:** The window manager needs a usable set before there are settings for it.
**Decision:** The shortcuts listed in [WINDOW-MANAGER.md](WINDOW-MANAGER.md) and four workspaces.
**Alternatives:** Configurable from the start; postponed.
**Consequences:** Changing them needs a new build until settings exist.

### D-028: File search without an index (2026-12-28)

**Context:** An index costs memory and disk activity all the time (D-007).
**Decision:** A thread looks through the names in the home directory only while someone is searching, with limits on results and names.
**Alternatives:** An index of our own or an existing indexing service.
**Consequences:** Large home directories on slow disks take longer and may be searched only in part. See [PANEL-AND-DOCK.md](PANEL-AND-DOCK.md).

### D-029: Desktop icons (2026-12-28)

**Context:** The desktop should show files and start programs, but a `.desktop` file can run anything.
**Decision:** The panel shows the desktop folder. A `.desktop` file starts only if it is executable or runs the same command as an installed application. `resvg` draws SVG icons and cannot load other files.
**Alternatives:** `librsvg` for SVG, a C library with more dependencies; line icons only.
**Consequences:** Together the icons and `resvg` made the panel's program file 1.4 MB larger. See [PANEL-AND-DOCK.md](PANEL-AND-DOCK.md).

### D-030: Look of applications (2026-12-28)

**Context:** GTK and Qt programs should match the shell and its accent.
**Decision:** Generate settings and themes for them, without replacing files of the user. Qt gets its shape from Breeze where that is installed.
**Alternatives:** Our own Qt style; it would have to be C++, which D-002 rules out.
**Consequences:** Without Breeze, Qt controls are nearly square. Programs with their own look do not follow. See [APPLICATION-LOOK.md](APPLICATION-LOOK.md).

### D-031: Lock screen (2026-12-28)

**Context:** The session cannot be locked. On X11 a lock is an ordinary program: if it crashes, the desktop is open.
**Decision:** Write `oneros-lock` as a separate program, first for X11, on `x11rb`, `tiny-skia` and `cosmic-text`, with the accepted design. PAM checks the password.
**Alternatives:** `xsecurelock` (robust, but C and with its own look), `i3lock` (one process that also draws and checks the password), locking inside the panel (a crash of the panel would unlock).
**Consequences:** PAM needs one new dependency and a service file installed by the distribution. X11 cannot give the guarantees of Wayland. It works in the nested session; unlocking with a real account is untried. See [LOCK-SCREEN.md](LOCK-SCREEN.md).

### D-032: nonstick for PAM (2026-12-28)

**Context:** D-031 needs PAM, whose interface is in C.
**Decision:** Use the crate `nonstick` (MIT), provided that it works. A trial outside the repository passed; see [LOCK-SCREEN.md](LOCK-SCREEN.md).
**Alternatives:** `pam-client2` (MPL-2.0), the second choice; `pam` (depends on an alpha version); our own bindings (more unsafe code).
**Consequences:** Builds need `libpam`. The crate is young, so it stays behind a small interface that allows replacing it. It leaves one copy of the password in freed memory, so each check runs in a process that ends afterwards.

### D-033: One search field (2026-12-28)

**Context:** The search opened with a field of its own right below the one in the panel, and the start menu had a third that also said "search".
**Decision:** Typing happens in the panel's field, and the search window shows only scopes, examples and results. The start menu keeps a field, which filters applications and can hand its text to the search.
**Consequences:** Layouts without a field in the panel need one in the window. See [PANEL-AND-DOCK.md](PANEL-AND-DOCK.md).

### D-034: Icons of applications (2026-12-28)

**Context:** The icons that toolkits bring did not fit the shell.
**Decision:** Applications with GTK and Qt, and the shell, use the icon theme Papirus-Dark, whose small symbols are white. A theme that the user chose for GTK wins.
**Alternatives:** An icon theme of our own; far more work than one set of icons for the shell.
**Consequences:** Papirus (GPL-3.0) is not part of OnerOS DE: a distribution has to install it, about 250 MB with its variants. Without it, the toolkits use their own icons. Icons of applications stay coloured. See [APPLICATION-LOOK.md](APPLICATION-LOOK.md).

### D-035: Switching windows (2026-12-28)

**Context:** Alt+Tab went through single windows, which is slow with many windows of one application.
**Decision:** Alt+Tab shows one entry for each application on the current workspace; a setting can include all workspaces. Super+Tab goes through the windows of the current application. Ctrl+Alt+Tab, Alt+Super+Tab, or a double click on the number of the current workspace in the panel, shows all windows.
**Consequences:** The window manager switches and the panel draws, so switching does not depend on the panel. See [WINDOW-MANAGER.md](WINDOW-MANAGER.md).

### D-036: Snapping windows (2026-12-28)

**Context:** Two windows side by side are common, also for those who do not want tiling.
**Decision:** Super with the arrow keys, or dragging a window to an edge of the screen, puts it on a half or a quarter. This can be turned off in the settings.
**Consequences:** Super+Up and Super+Down keep maximizing and minimizing. Floating windows stay the default. The place is shown as a translucent area (D-040), and a window is offered for a free half.

### D-037: Exchange rates (2026-12-28)

**Context:** The planned calculator converts currencies.
**Decision:** Rates come from the National Bank of Poland (NBP) for now.
**Consequences:** Not implemented. How often they are fetched is open.

### D-038: One settings window (2026-12-28)

**Context:** Personalization was a surface of its own, and snapping and switching needed settings too.
**Decision:** One window with pages at the left, modelled on the settings of macOS 26, with a search field. Personalization is part of it.
**Consequences:** It runs in the panel's process, which saves loading fonts again, but closes with it. Only settings that work are shown.

### D-039: Categories, account and power in the start menu (2026-12-28)

**Context:** With many applications the list alone is long, and log out, lock and power need more than one button.
**Decision:** One row of categories below the field, which scrolls. Two buttons open lists for account and power. Everything that ends programs or suspends asks first.
**Consequences:** The action center no longer has these buttons. Switching the user is on the lock screen (D-031) and stays dimmed here.

### D-040: The server keeps the content of windows (2026-12-28)

**Context:** Pictures of covered windows were old or missing, and a dragged window had only an outline to show its place.
**Decision:** `oneros-wm` redirects frames with Composite in automatic mode. The server keeps their content and shows it itself, so D-016 stands.
**Consequences:** Pictures are current without polling. The server needs memory for every shown window, about 4 MB for one that fills 1280 by 800. Fullscreen windows are left out, so that games and films draw directly. The effect on speed with hardware acceleration has not been measured.

### D-041: Calendar (2026-12-28)

**Context:** The clock leads to a calendar with events, and reminders have to come while no window is open.
**Decision:** The calendar is a window of `oneros-panel`, like the settings (D-038). Events are kept in one iCalendar file.
**Consequences:** The timer of the clock, which wakes once a minute anyway, also looks for reminders, so no further process is needed. Other programs can read the events. A fault in the calendar affects the panel, which the session manager restarts. There is no synchronization with other computers.

### D-042: Shared UI code (2026-12-28)

**Context:** The lock screen, and later the file manager and task manager, need the timers, popups and controls that were inside the panel.
**Decision:** They move to a library, `oneros-ui`, which knows no display server. Popups, grabs and the reading of keys on X11 are in `oneros-x11`.
**Alternatives:** `iced`, `egui` and `slint` bring their own look and event loop, and more memory; GTK and Qt are not in Rust, and Qt needs C++.
**Consequences:** No new dependency. It is a first version: controls move there once a second program needs them, not before.

### D-043: An agent of our own for passwords (2026-12-28)

**Decision:** `oneros-agent`, a process of its own as the authentication agent of polkit ([SESSION.md](SESSION.md#asking-for-a-password)). In the panel, a password would be in the memory of a large process that also shows pictures and icons of others. It takes about 2 MB while it waits. `rustbus` 0.19 is used here as well; it cannot send error messages, so the agent writes these itself, which is one more reason to look at that choice again. Implemented as a first version, not tried with the real polkit.

### D-044: Drives through UDisks (2026-12-28)

**Decision:** Mounting through `udisksctl`, as a program, and the list of drives from the files of udev ([APPLICATIONS.md](APPLICATIONS.md)). Speaking to UDisks over D-Bus would give better messages. Implemented, not tried with real drives.

### D-045: Icons of installed themes (2026-12-28)

**Decision:** `oneros-icons`, a library that finds icons of installed themes and draws them with `resvg` ([APPLICATION-LOOK.md](APPLICATION-LOOK.md)). Implemented as a first version.

### D-046: Glass in our applications (2026-12-28)

**Decision:** Glass in windows of our applications, from the blurred wallpaper, not from what is behind the window. Implemented as a first version.

### D-047: One scale, and own resolutions (2026-12-28)

**Decision:** One scale for the whole desktop, set in the settings and handed to GTK and Qt, and own resolutions through RandR ([PANEL-AND-DOCK.md](PANEL-AND-DOCK.md)). Not a scale for each monitor. Implemented on X11 as a first version.

### D-048: Default applications (2026-12-28)

**Decision:** Default applications in `oneros-mimeapps.list` and `xdg-terminals.list`, as the standards of freedesktop.org describe, so that `xdg-open` follows them and other desktops of the same user do not.

### D-049: `nix` in `oneros-core` (2026-12-28)

**Decision:** `oneros-core` depends on `nix` (feature `fs`), to rename files without overwriting others.

### D-050: The dock follows the workspace (2026-12-28)

**Decision:** Beside the pinned applications, the dock shows only those with a window on the current workspace. "Pokazuj aplikacje z innych pulpitów" (`dock-all-workspaces`), off by default, adds those of all others.
**Consequences:** It matches Alt+Tab (D-035). What runs elsewhere is seen in the overview and by the marks below the numbers of workspaces. Implemented on X11.

### D-051: Growing icons of the dock (2026-12-28)

**Decision:** Icons grow below the pointer, by 20% within 160 ms. Whether, how much and how fast are settings apart from the one for all animations.
**Consequences:** Without animations, icons still grow, but at once. Implemented on X11.

### D-052: Panel and dock on several monitors (2026-12-28)

**Decision:** Both are on the main monitor. Two settings, off by default, add the panel or the dock to all others, where they show the same.
**Consequences:** Every further monitor needs memory for its own surfaces; this has not been measured. Implemented on X11, tried with virtual monitors only.

### D-053: Text fields (2026-12-28)

**Decision:** All fields share one implementation in `oneros-ui`, with selection, the keys for the clipboard and a menu. Passwords, on the lock screen and in `oneros-agent`, have the same field, but cutting and copying are never possible.
**Consequences:** A password that was pasted cannot be made visible on the lock screen, or anyone in front of it could read the clipboard ([LOCK-SCREEN.md](LOCK-SCREEN.md)). `oneros-ui` depends on `zeroize`, which was in use already.

### D-054: Another desktop from the lock screen (2026-12-28)

**Decision:** Off by default. Choosing one asks twice, because it ends the session, and nothing happens without the right password. A preview asks once.
**Consequences:** Unsaved changes are lost, and the password is needed again at the login screen. How the choice reaches the login screen is D-061. Implemented as a first version, never run against a real login screen.

### D-055: Quick actions (2026-12-28)

**Decision:** Quick actions through `wpctl`, `nmcli` and `systemctl` where they exist ([ACTION-CENTER.md](ACTION-CENTER.md)). Implemented as a first version; events over D-Bus may replace them. Since 2026-12-29 the sound goes directly to its server, and network, Bluetooth and lights over D-Bus; see the proposals.

### D-056: Construction of the lock screen (2026-12-28)

**Decision:** The construction of the lock screen: a small guard process that alone can unlock, a second process that draws, and a short-lived one that checks each password ([LOCK-SCREEN.md](LOCK-SCREEN.md)). Implemented on X11 as a first version.

### D-057: Rescue (2026-12-28)

**Decision:** `oneros-rescue`, a process of its own for the shortcut that restarts a shell that hangs ([SESSION.md](SESSION.md#when-the-shell-hangs)). In the window manager or the panel it would hang with them; in the session manager it would add X11 to a process that knows no display server. It wakes up for every key.

### D-058: Our applications (2026-12-28)

**Decision:** Applications of our own, such as the file manager and the log viewer, each as a separate process on one shared window layer (`App` in `oneros-ui`, `app` in `oneros-x11`), without a toolkit ([APPLICATIONS.md](APPLICATIONS.md)). Implemented as a first version. A crash then ends one window, at the price of about 14 MB for each.

### D-059: Music player (2026-12-28)

**Decision:** The music player of the action center speaks MPRIS from a thread of `oneros-panel` that lives only while the action center is open, with `rustbus` as elsewhere. Pictures of covers are decoded by `oneros-image`, a small library that was part of `oneros-files` (`jpeg-decoder`, `png`, `gif`, `image-webp`: all pure Rust, MIT or Apache-2.0). They come from other programs, which makes the memory-safe decoders and their limits on size matter. Implemented and tried with mpv on x86_64 only.

### D-060: D-Bus (2026-12-28)

**Decision:** Hearing of coming sleep from logind over D-Bus, on a thread of `oneros-session`, with `rustbus` 0.19 (MIT, pure Rust, no runtime; it brings about ten small crates, among them older versions of `nix` and `syn`). Alternatives: `zbus`, which is better maintained but brings an asynchronous runtime; `dbus`, which needs a C library; a helper such as `xss-lock`, which is one more process. As a server it cannot send error messages, so `oneros-core` writes these; with that, notifications and the agent of polkit work. The tray (D-066) works with it as well. Implemented and tested with a stand-in for logind; the crate was not built for ARM or x86.

### D-061: Changing to another desktop (2026-12-28)

**Decision:** For D-054, storing the choice in AccountsService and then ending the session ([LOCK-SCREEN.md](LOCK-SCREEN.md)). The alternative, a second session beside the locked one through `dm-tool`, keeps programs open but takes the memory of two desktops and works with LightDM only. Implemented as a first version.

### D-062: Screensaver (2026-12-28)

**Decision:** The screensaver as a state of the lock screen, not a program of its own ([LOCK-SCREEN.md](LOCK-SCREEN.md)). Implemented as a first version.

### D-063: Monitors (2026-12-28)

**Decision:** Monitors arranged by the settings page inside the panel through RandR, not by a program such as `xrandr` or `autorandr`: changes are applied together, must be confirmed within 15 seconds, and are remembered for each set of monitors in `displays.conf` ([PANEL-AND-DOCK.md](PANEL-AND-DOCK.md)). Implemented on X11 as a first version.

### D-064: Hiding panel and dock (2026-12-28)

**Decision:** Panel and dock that hide always or only from windows, each with its own setting, visible by default. The window manager tells whether a window reaches into their place, so that the panel need not follow every window ([WINDOW-MANAGER.md](WINDOW-MANAGER.md)). Implemented on X11 as a first version.

### D-065: Licence (2026-12-29)

**Decision:** GNU General Public License 3.0. It is recorded as `GPL-3.0-only`, for code, documentation and wallpapers.
**Consequences:** Changed versions that are passed on must stay under it. The licences of all dependencies allow this; `make licences` checks them against `deny.toml`. Code under GPL-2.0 only cannot be taken in. "Or any later version" can be added as long as everybody who contributed agrees. Those who pass on builds must also add the notices of the crates.

### D-066: Icons of programs in the panel (2026-12-29)

**Decision:** The panel shows the tray, left of the status icons ([PANEL-AND-DOCK.md](PANEL-AND-DOCK.md)).
**Consequences:** It uses StatusNotifier and dbusmenu through `rustbus`, on a thread of `oneros-panel` like the notifications, so no crate was added. The older XEmbed is left out: it embeds foreign windows, exists on X11 only and does not fit Glass. Implemented on X11 as a first version.

### D-067: Bell in the dock (2026-12-29)

**Decision:** As in the design of `oneros-2026`, the dock ends with a button for notifications, which opens their list and marks new ones.
**Consequences:** The list is the same as in the action center, which keeps it. Implemented on X11.

### D-068: Card for volume and light (2026-12-29)

**Decision:** When a key changes the volume, the brightness or the light below the keys, a card in the middle of the screen shows it with a bar ([ACTION-CENTER.md](ACTION-CENTER.md#keys-for-volume-and-light)). Implemented on X11.

### D-069: Sound and Bluetooth in the settings (2026-12-29)

**Decision:** The settings offer the output and the input of the sound, the volume of programs, and Bluetooth devices with pairing ([ACTION-CENTER.md](ACTION-CENTER.md#sound)). Implemented on X11 as a first version, not tried with real devices.

## Proposals requiring validation

- An own small client for the native protocol of PulseAudio, on a thread of `oneros-panel`, for PipeWire and PulseAudio. `wpctl` only knows PipeWire and tells no changes; `libpulse` is a C library with its own main loop; the crate `pulseaudio` brings an asynchronous runtime. The price is about 600 lines to keep. Implemented as a first version.
- Network, Bluetooth, battery and lights on another thread, over D-Bus, with `nmcli`, `rfkill` and `busctl` left for the switches. Implemented as a first version.
- Unix Domain Sockets for private internal IPC and D-Bus for desktop ecosystem integration.
- Shared backend-independent interfaces for desktop concepts, with separate Wayland and X11 implementations. The rules for windows in `oneros-core` are such a part; only X11 uses them so far.
- `make` targets for cross builds. Those for building, testing and running are in use; cross builds are untested.
- Notifications in `oneros-panel`, on a thread of their own ([ACTION-CENTER.md](ACTION-CENTER.md)). A process of its own would survive a restart of the panel and keep pictures of other programs out of it, but need about 14 MB and its own windows. Implemented as a first version.

## Open technical questions

1. How does the Wayland session recover when the compositor crashes, and should window policy be a separate process there?
2. Does Smithay run well on a real screen through DRM dumb buffers on hardware without usable OpenGL?
3. Which IPC contracts are needed between the session manager, compositor, shell and services?
4. Which exact x86 and ARM ABI/toolchain baselines can dependencies support?
5. What is the minimum tested hardware baseline for each release?
6. Which components are critical on Wayland? On X11 only the window manager is (D-023).

## Decision policy

Record significant changes with context, alternatives considered, consequences and date. Do not silently turn a candidate or proposal into an agreed decision.
