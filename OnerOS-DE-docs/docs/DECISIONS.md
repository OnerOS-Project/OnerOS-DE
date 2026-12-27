# Architecture Decision Record

This file records currently agreed project direction. Update it when a decision changes.

## Agreed decisions

| ID | Topic | Decision |
|---|---|---|
| D-001 | Primary language | Rust |
| D-002 | C integration | C is allowed when required; C++ is not planned |
| D-003 | Display targets | Wayland and X11 from the beginning |
| D-004 | Wayland compositor | Smithay is a candidate, not yet a final selection |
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

### D-015: Default accent color (2026-12-27)

**Context:** The documentation named a blue accent, while the Web Preview used green. The blue was only an example.
**Decision:** The default accent is green, `#47b895`. Users may still choose another accent.
**Alternatives:** A blue accent; rejected because it would diverge from the existing visual identity.
**Consequences:** White text on this accent has a contrast of only 2.45:1, so text and icons placed on it must be dark (`#181818` gives 7.24:1). The accent itself is readable on the dark surfaces, from 5.15:1 on `#333333` to 7.24:1 on `#181818`.

## Proposals requiring validation

- Unix Domain Sockets for private internal IPC and D-Bus for desktop ecosystem integration.
- Shared backend-independent interfaces for desktop concepts, with separate Wayland and X11 implementations.
- Session manager with bounded restart policies.
- X11 through an own window manager built on `x11rb`, and Wayland through Smithay with a software rendering path; see [DISPLAY-BACKENDS.md](DISPLAY-BACKENDS.md) for the comparison. Prototypes X1 and W1 both passed; awaiting a decision.
- A `make` command interface for build, test, run and cross-build targets.

## Open technical questions

1. Which X11 implementation model will be used, and which component owns window management there?
2. Which Wayland compositor architecture and Smithay backend strategy will be used?
3. Which IPC contracts are needed between the session manager, compositor, shell and services?
4. Which exact x86 and ARM ABI/toolchain baselines can dependencies support?
5. What is the minimum tested hardware baseline for each release?
6. Which components are critical to session survival, and which can be independently restarted?

## Decision policy

Record significant changes with context, alternatives considered, consequences and date. Do not silently turn a candidate or proposal into an agreed decision.
