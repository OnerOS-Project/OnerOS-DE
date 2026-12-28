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

## Proposals requiring validation

- Unix Domain Sockets for private internal IPC and D-Bus for desktop ecosystem integration.
- Shared backend-independent interfaces for desktop concepts, with separate Wayland and X11 implementations.
- The shortcuts and four workspaces described in [WINDOW-MANAGER.md](WINDOW-MANAGER.md). Implemented, open to change.
- The restart limits and session file format described in [SESSION.md](SESSION.md). Implemented, open to change.
- Panel, dock and start menu in one process, the wallpaper in another; reasons in [PANEL-AND-DOCK.md](PANEL-AND-DOCK.md) and [WALLPAPERS.md](WALLPAPERS.md). Implemented, open to change.
- The `_ONEROS_WALLPAPER` property described in [WALLPAPERS.md](WALLPAPERS.md). Implemented, open to change.
- The `_ONEROS_APPEARANCE_CHANGED` message described in [PANEL-AND-DOCK.md](PANEL-AND-DOCK.md). Implemented, open to change.
- Searching files without an index, in a thread of the panel that lives only during a search ([PANEL-AND-DOCK.md](PANEL-AND-DOCK.md)). Implemented as a prototype, open to change.
- Quick actions in the process of the panel, using `wpctl`, `nmcli` and `systemctl` where they exist ([ACTION-CENTER.md](ACTION-CENTER.md)). Implemented as a first version, open to change.
- Three sizes of window frames, and the `_ONEROS_LAUNCH` request that makes applications children of the window manager ([WINDOW-MANAGER.md](WINDOW-MANAGER.md)). Implemented, open to change.
- Desktop icons in the process of the panel, with `resvg` for SVG files, and which `.desktop` files may start programs ([PANEL-AND-DOCK.md](PANEL-AND-DOCK.md)). Implemented as a first version, open to change.
- The look of GTK and Qt applications as described in [APPLICATION-LOOK.md](APPLICATION-LOOK.md). Implemented, open to change.
- A `make` command interface for build, test, run and cross-build targets.

## Open technical questions

1. How does the Wayland session recover when the compositor crashes, and should window policy be a separate process there?
2. Does Smithay run well on a real screen through DRM dumb buffers on hardware without usable OpenGL?
3. Which IPC contracts are needed between the session manager, compositor, shell and services?
4. Which exact x86 and ARM ABI/toolchain baselines can dependencies support?
5. What is the minimum tested hardware baseline for each release?
6. Which components are critical to session survival, and which can be independently restarted?

## Decision policy

Record significant changes with context, alternatives considered, consequences and date. Do not silently turn a candidate or proposal into an agreed decision.
