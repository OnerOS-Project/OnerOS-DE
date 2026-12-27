# Design Philosophy and Engineering Principles

## 1. Product vision

OnerOS DE is a modern, lightweight, intuitive and customizable Linux desktop environment. It aims to combine a coherent and approachable interface with the flexibility of Linux, without requiring modern hardware.

The Web Preview is a visual and behavioral reference. Its web implementation is not a blueprint for the native architecture.

## 2. Legacy hardware first

Very old and low-resource computers are a primary design consideration.

- Minimize CPU, memory and storage overhead.
- Avoid unnecessary background services and polling.
- Do not require blur, transparency or advanced compositing for the core experience.
- Provide useful behavior when hardware acceleration is unavailable.
- Keep optional effects separate from essential functionality.
- Avoid assuming modern CPU instruction sets unless the target explicitly guarantees them.
- Measure idle and interactive resource use on representative hardware.

Performance is an architectural requirement, not merely an optional theme.

## 3. Zero unnecessary work

- Prefer event-driven updates.
- Redraw only damaged or changed regions where the graphics stack allows it.
- Stop animation scheduling when an animation completes.
- Avoid continuous rendering of idle surfaces.
- Avoid redundant state changes and background polling.
- Release resources when they are no longer needed.

The idle desktop should perform as little work as reasonably possible.

## 4. Stability first

- Isolate failures between major components.
- A panel or dock failure should not unnecessarily terminate the compositor.
- Validate configuration before applying it.
- Provide safe defaults and recovery paths.
- Make services restartable where practical.
- Keep IPC contracts explicit and versionable.
- Prefer predictable behavior over decorative effects.

## 5. Legacy-friendly motion and effects

- Use short, restrained transitions.
- Respect reduced-motion preferences.
- Avoid expensive blur and layered transparency on constrained hardware.
- Keep input responsive during transitions.
- Provide a coherent opaque appearance when effects are disabled.

## 6. Consistent visual identity

The visual direction is dark-first, with green accents (`#47b895`), clear typography, recognizable controls and restrained use of transparency. The default desktop layout is a top panel and a dock.

Visual identity must not depend on GPU-intensive effects. Opaque surfaces must remain first-class, not degraded fallbacks.

## 7. Customization

Planned customization includes themes, accent colors, wallpapers, panel and dock behavior, and performance profiles. Customization must not compromise accessibility, stability or performance.

## 8. Accessibility

- Keyboard navigation and predictable focus.
- Readable contrast and scalable interface elements.
- Reduced-motion support.
- HiDPI and multi-monitor considerations.
- Consistent menus, dialogs and notifications.
- Persistent, validated user preferences.

## 9. Quality gates

Evaluate major components for CPU and memory use, idle use, low-end hardware behavior, stability and recovery, Wayland/X11 behavior, CPU architecture compatibility, accessibility, suspend/resume and display reconfiguration.

Do not claim a target platform or feature is supported until it has been built and tested.
