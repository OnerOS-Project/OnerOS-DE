# Desktop Experience

## 1. Default layout

The agreed default desktop layout is a top panel, a dock and a desktop background/wallpaper. Three layouts are agreed (D-017); [PANEL-AND-DOCK.md](PANEL-AND-DOCK.md) specifies them. Dimensions and behavior remain subject to native prototypes and usability testing.

## 2. Top panel

Planned responsibilities:
- Clock and date.
- System status indicators.
- Access to desktop controls and settings.
- Application or workspace context where appropriate.

The panel should remain readable, compact and usable at low resolutions.

## 3. Dock

Planned responsibilities:
- Favorites and pinned applications.
- Running application indication.
- Application launching and switching.
- Configurable visibility and position may be considered later.

Avoid expensive always-running effects. Dock animations must respect performance settings and reduced-motion preferences.

## 4. Window behavior

Floating windows are the default. Optional tiling is a planned mode, not a requirement for the first prototype.

Expected operations include moving, resizing, focusing, maximizing, minimizing and closing windows. Dialogs and transient windows should behave predictably.

## 5. Launcher and switcher

Planned features:
- Search installed applications.
- Display application names and icons.
- Show favorites and optionally recent applications.
- Switch between running windows.
- Support keyboard navigation.

## 6. Visual language

- Dark-first surfaces.
- Green accent color, `#47b895` by default (D-015).
- Clear typography and recognizable controls.
- Consistent spacing, borders and corner treatment.
- Restrained transitions.
- Optional transparency only where hardware supports it comfortably.

The system must look intentional with effects disabled.

## 7. Themes and performance profiles

Potential themes include default OnerOS, dark/light variants, compact and classic-inspired variants. Final names and exact theme inventory are open.

Performance profiles are planned as Legacy (minimal effects and resource usage), Balanced (restrained effects), Enhanced (optional effects when hardware allows) and Custom. All profiles must retain essential desktop functionality.
