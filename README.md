# OnerOS DE

A lightweight, Rust-first Linux desktop environment for low-end and legacy hardware.

![The desktop with the action center](OnerOS-DE-docs/images/desktop.png)

**Status:** early development, version 0.1.0. A desktop for X11 works: windows, panel, dock, start menu, search, settings, notifications, lock screen, file and task manager. It has only been tried in a virtual machine and in a nested window, not on real hardware, and nobody has reviewed the lock screen from outside. The interface is in Polish. There is no Wayland session yet. Direction and requirements are in the [documentation](OnerOS-DE-docs/README.md).

## Screenshots

| | |
|---|---|
| ![Start menu](OnerOS-DE-docs/images/start-menu.png)<br>Start menu | ![Search](OnerOS-DE-docs/images/search.png)<br>Search |
| ![Two windows side by side](OnerOS-DE-docs/images/windows.png)<br>Two windows side by side | ![Overview of all windows](OnerOS-DE-docs/images/overview.png)<br>Overview of all windows |
| ![File manager](OnerOS-DE-docs/images/files.png)<br>File manager | ![Task manager](OnerOS-DE-docs/images/tasks-resources.png)<br>Task manager |
| ![Settings](OnerOS-DE-docs/images/settings.png)<br>Settings | ![Lock screen](OnerOS-DE-docs/images/lock-password.png)<br>Lock screen |

More are in [`OnerOS-DE-docs/images`](OnerOS-DE-docs/images). They come from a nested session with sample files; volume, brightness and network show sample values there.

## Installation

```sh
scripts/install-nixos.sh          # NixOS: builds, then shows what to add
scripts/install.sh --dry-run      # other distributions: shows what would happen
```

See [INSTALLATION.md](OnerOS-DE-docs/docs/INSTALLATION.md). Keep another desktop to fall back to.

## Development

```sh
nix develop    # enter the environment
make check     # formatting, clippy and tests
make run       # open the desktop in a nested window
make help      # all commands
```

Without Nix, install rustup, GNU Make and a C compiler. rustup picks the Rust version from `rust-toolchain.toml`.

## Layout

| Path | Contents |
|---|---|
| `crates/oneros-core` | Types shared by components; independent of Wayland and X11 |
| `crates/oneros-wm` | X11 window manager |
| `crates/oneros-draw` | Drawing for shell components |
| `crates/oneros-image` | Reads pictures only as large as they are shown, for thumbnails and covers |
| `crates/oneros-icons` | Icons of the installed themes, for the shell and applications |
| `crates/oneros-rescue` | The shortcut that restarts a shell that hangs |
| `crates/oneros-nested` | Only for development: lets `make run` fill the screen |
| `crates/oneros-ui` | Colours, keys, timers and controls for shell components |
| `crates/oneros-agent` | Asks for a password when polkit wants one, X11 only so far |
| `crates/oneros-files` | File manager, X11 only so far |
| `crates/oneros-logs` | Viewer for the logs of the system and the desktop, X11 only so far |
| `crates/oneros-tasks` | Task manager: applications, processes and resources, X11 only so far |
| `crates/oneros-lock` | Lock screen and screensaver, X11 only so far; needs `libpam` |
| `crates/oneros-panel` | Panel, dock and start menu, X11 only so far |
| `crates/oneros-wallpaper` | Wallpaper and the blurred copy for Glass, X11 only so far |
| `crates/oneros-x11` | X11 code shared by the shell components |
| `crates/oneros-session` | Session manager: starts, restarts and stops components |
| `assets` | Wallpapers |
| `data`, `scripts`, `nix` | Session entry, installation, NixOS package and module |
| `prototypes` | Throwaway backend experiments with their own workspace |
| `OnerOS-DE-docs` | Specifications, decisions and contributor rules |
| `.claude` | Agents, skills and the nested session MCP server |

## Other architectures

Optional. For example, for ARM64 on an x86_64 machine:

```sh
nix develop .#arm64    # C cross toolchain and QEMU
make target-arm64      # Rust target, once
make build-arm64 test-arm64
```

`x86` and `armhf` work the same way. `x86` requires SSE2 and `armhf` means ARMv7 with hardware floating point; the final baselines are still an open question. See the documentation for what has actually been tested.

## Licence

Copyright © 2026 Kamil Klubuntu and contributors.

OnerOS DE is free software under the [GNU General Public License, version 3](LICENSE) only, wallpapers included. It comes without any warranty. `make licences` checks that the licences of all dependencies fit. How to take part is in [CONTRIBUTING.md](CONTRIBUTING.md), what changed in [CHANGELOG.md](CHANGELOG.md).
