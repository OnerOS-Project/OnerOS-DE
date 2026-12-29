# OnerOS DE

A modern, lightweight Linux desktop environment designed to remain usable on low-end and legacy hardware.

OnerOS DE is in early development. This repository contains the native desktop environment project; the browser-based Web Preview is a separate visual and interaction reference.

## Project direction

- **Native stack:** Rust-first, with C only where system integration or existing libraries require it. C++ is not planned.
- **Display systems:** Wayland and X11 are both project targets from the beginning, with backend-specific implementations behind shared interfaces.
- **Window management:** floating by default, with optional tiling.
- **Default desktop:** top panel, dock and desktop background.
- **Hardware:** prioritize very old and low-resource computers. x86_64 and ARM64 are initial priority targets; x86 and ARMHF are additional targets. Older Pentium compatibility is a future goal, not an initial-release requirement.
- **Build:** Cargo for Rust, GNU Make for project orchestration, and the target toolchain's linker (normally `ld` via the compiler toolchain).
- **Processes:** major desktop components run as separate, restartable processes where isolation is useful.

## Documentation

Start with [specs/README.md](specs/README.md).

| Document | Contents |
|---|---|
| [Design principles](specs/DESIGN-PRINCIPLES.md) | Product philosophy, performance and accessibility |
| [Architecture](specs/ARCHITECTURE.md) | Processes, IPC, compositor backends and desktop layers |
| [Desktop experience](specs/DESKTOP-EXPERIENCE.md) | Panel, dock, windows, launcher and visual identity |
| [Installation](specs/INSTALLATION.md) | Scripts for NixOS and other distributions, the NixOS module, removal |
| [Development workflow](specs/DEVELOPMENT.md) | Nested development session, testing and debugging |
| [Build and platforms](specs/BUILD-AND-PLATFORMS.md) | Cargo, Make, C toolchain, CPU targets and legacy compatibility |
| [Roadmap and status](specs/ROADMAP.md) | Priorities and implementation status |
| [Architecture decisions](specs/DECISIONS.md) | Current decisions and open questions |
| [Agent instructions](SKILLS/AGENTS.md) | Rules for AI agents and contributors |

## Web Preview

[OnerOS Web Preview](https://github.com/OnerOS-Project/Web-Preview) is a browser-based prototype used as a visual and behavioral reference. It is not the native desktop implementation.

## Project status

Early development: a basic X11 desktop works, a Wayland session does not exist yet. [Roadmap and status](specs/ROADMAP.md) says what is done. Documents also describe intended requirements, which do not imply that features are implemented.

## Contributing

Before making a substantial architectural change, review [Architecture decisions](specs/DECISIONS.md) and discuss the proposal. Follow [SKILLS/AGENTS.md](SKILLS/AGENTS.md) when using coding agents.
