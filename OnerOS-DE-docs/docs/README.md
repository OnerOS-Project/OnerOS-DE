# OnerOS DE Documentation

This directory contains project-level specifications for the native OnerOS desktop environment.

## Reading order

1. [Design principles](DESIGN-PRINCIPLES.md) — what the system optimizes for.
2. [Architecture](ARCHITECTURE.md) — how the native desktop is structured.
3. [Desktop experience](DESKTOP-EXPERIENCE.md) — user-facing behavior and layout.
4. [Installation](INSTALLATION.md) — on NixOS and other distributions.
5. [Development workflow](DEVELOPMENT.md) — how to develop and test without logging out of the host session.
6. [Build and platforms](BUILD-AND-PLATFORMS.md) — toolchain and hardware targets.
7. [Roadmap and status](ROADMAP.md) — priorities and implementation status.
8. [Architecture decisions](DECISIONS.md) — decisions and open questions.
9. [Display backend comparison](DISPLAY-BACKENDS.md) — options for X11 and Wayland, with measurements.
10. [Session manager](SESSION.md) — session file, restarts, shutdown and logs.
11. [X11 window manager](WINDOW-MANAGER.md) — shortcuts, behaviour, and the interface for panels.
12. [Panel and dock](PANEL-AND-DOCK.md) — design of the layouts, and what `oneros-panel` implements.
13. [Action center](ACTION-CENTER.md) — quick settings, network, Bluetooth, notifications and the Glass style.
14. [Wallpapers](WALLPAPERS.md) — supplied pictures, and how `oneros-wallpaper` shows them.
15. [Look of applications](APPLICATION-LOOK.md) — how GTK and Qt programs get our colours.
16. [Lock screen](LOCK-SCREEN.md) — design and construction of `oneros-lock`.
17. [Applications](APPLICATIONS.md) — file manager, log viewer and task manager.
18. [Agent instructions](../SKILLS/AGENTS.md) — contributor and coding-agent rules.

## Status vocabulary

- **Agreed:** explicitly selected project direction.
- **Planned:** intended functionality that has not necessarily been implemented.
- **Candidate:** a technology or approach under consideration.
- **Future goal:** desirable compatibility or functionality not required for the first release.
- **Open:** requires a prototype, research or an explicit decision.

Specifications should be updated when implementation reveals a constraint or a decision changes. Keep implementation status honest and link requirements to tests or code once they exist.
