# Native Architecture

## 1. Architectural goals

The native desktop should be modular, testable in a nested session, and able to target both Wayland and X11. Desktop behavior should not be unnecessarily coupled to one display backend.

## 2. Language and build boundaries

- Rust is the primary implementation language.
- C is permitted for system integration, existing C libraries and interfaces without suitable Rust alternatives.
- C++ is not part of the planned stack.
- Keep unsafe FFI boundaries small, documented and wrapped by safe Rust APIs where possible.

## 3. Display backends

Wayland and X11 are both project targets from the beginning.

Use shared interfaces for desktop concepts such as outputs, windows, focus, workspaces and input where practical. Backend implementations must explicitly handle differences in protocol capabilities and security models; do not pretend the two systems have identical semantics.

Smithay is a candidate for the Wayland compositor implementation, not a final commitment. The X11 implementation strategy also needs a technical prototype and decision.

## 4. Multi-process model

Major components should run in separate processes when that improves fault isolation and restartability.

Conceptual components:

- **Session manager:** starts, monitors and restarts the desktop components.
- **Compositor / window manager:** owns display-server or window-manager responsibilities appropriate to the active backend.
- **Desktop shell:** desktop background and system surfaces.
- **Panel and dock:** navigation, status and application access.
- **System integration services:** audio, network, brightness, power and related controls.

Do not create a process for every small feature. Process boundaries must justify their memory, startup and IPC overhead, especially on legacy hardware.

A crash in a non-critical UI component should not take down unrelated components. The compositor/session boundary requires particular care because backend ownership differs between Wayland and X11.

## 5. IPC

Proposed division:

- Unix Domain Sockets for private, project-internal APIs where a compact custom protocol is appropriate.
- D-Bus for integration with desktop services and existing Linux applications.
- Use existing standard interfaces when available rather than inventing replacements.

IPC contracts should be documented, versioned where necessary, validate incoming data, handle peer disconnection and define restart/reconnection behavior.

The IPC technology split is a proposal to validate with a prototype, not an immutable implementation decision.

## 6. Desktop layers

The conceptual desktop layers are:

- **Background:** wallpaper and desktop background.
- **Window:** application windows.
- **System Surface:** panel, dock and desktop controls.
- **Overlay:** notifications, menus, popups and transient UI.

Map these concepts to the appropriate native primitives for each backend. Do not assume the browser preview's layer model maps one-to-one to Wayland or X11 APIs.

## 7. Window management

Floating is the default interaction model. Optional tiling may be enabled by the user.

Core operations include open, close, focus, raise, move, resize, maximize, minimize, dialogs, workspaces and multiple outputs. Respect the active backend's rules and the application's window hints.

## 8. Application discovery and activation

Use standard Linux application metadata, including desktop entries, application IDs and icons. Planned capabilities include search, favorites, recent and running applications, and D-Bus activation where available.

Single-instance behavior must be application-aware; do not force it on applications that do not support it.

## 9. Failure handling

Define which components are critical, restartable or session-ending. The session manager should apply bounded restart policies to avoid crash loops, preserve useful logs and provide a safe recovery path.
