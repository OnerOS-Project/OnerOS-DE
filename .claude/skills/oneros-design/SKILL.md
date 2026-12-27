---
name: oneros-design
description: Visual and interaction design rules for the native OnerOS DE, with reference tokens from the Web Preview. Use when designing, specifying, implementing or critiquing any OnerOS surface such as the panel, dock, launcher, window decorations, notifications, themes, icons or settings.
---

# OnerOS design

The specs are `OnerOS-DE-docs/docs/DESKTOP-EXPERIENCE.md` and `DESIGN-PRINCIPLES.md`. Exact values from the Web Preview are in [reference-tokens.md](reference-tokens.md); it is a reference for look and behaviour, not a blueprint.

## Fixed

- Dark-first, green accent `#47b895` (D-015) with dark text on it, top panel plus dock, floating windows.
- **Opaque comes first.** Design the version without blur, transparency or shadows, and make it look finished. Effects are added on top and never carry meaning.
- Every surface works at 800x600, by keyboard alone, with animations off, and at 2x scale.

## Cost of a visual choice

The target is old hardware, often without GPU acceleration, so judge each element by the pixels it repaints and how often.

- Nothing moves while idle: no pulsing, no shimmer, no seconds on the clock by default.
- Animate small areas, briefly, and stop. Full-screen fades and live-resizing blur are the expensive cases.
- Prefer flat fills and 1px borders to gradients and large soft shadows. Borders separate surfaces when shadows are off.

## Specifying a surface

1. **Purpose** and the one thing it must make easy.
2. **Layout** in logical pixels, with minimum and maximum sizes, and what gives way at 800x600.
3. **Tokens** by role (`surface`, `text-muted`, `accent`), never raw hex in a component.
4. **States:** default, hover, pressed, keyboard focus, disabled, active or running, urgent, empty, error.
5. **Input:** pointer, full keyboard path, focus order, Escape.
6. **Motion:** property, duration, easing, area repainted, and the reduced-motion version.
7. **Profiles:** Legacy, Balanced, Enhanced. Legacy keeps every function.
8. **Backend:** anything that may differ between Wayland and X11, such as reserved space, global shortcuts or popup positioning.
9. **Open questions.** Sizes are not agreed; mark proposals as proposals.

Contrast: at least 4.5:1 for text, 3:1 for large text, icons and focus rings, checked against every background they sit on. Calculate it. Never signal state by colour alone.

## Showing it

For comparison, build a static HTML mockup at true pixel size, using system fonts and no effects the native version cannot afford. Use Figma when the user asks for it or gives a link. Mockups are throwaway: the product is native, not web.
