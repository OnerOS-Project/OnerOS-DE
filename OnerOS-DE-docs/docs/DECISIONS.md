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

## Proposals requiring validation

- Unix Domain Sockets for private internal IPC and D-Bus for desktop ecosystem integration.
- Shared backend-independent interfaces for desktop concepts, with separate Wayland and X11 implementations.
- Session manager with bounded restart policies.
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
