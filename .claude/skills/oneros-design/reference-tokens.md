# Web Preview reference tokens

Read from `src/styles/tokens/` in https://github.com/OnerOS-Project/Web-Preview at commit `11d7848` (2026-09-03). These are the preview's values, not agreed native values.

## Conflict: accent

The preview's default accent is **green, `#47b895`**, also in its active borders and taskbar border. The native docs specify a **blue** accent. The docs win. No exact blue has been agreed; the preview's only default blue is its info colour `#3b82f6`. Propose a value and mark it as a proposal. Do not carry the green over.

## Colour

| Role | Value |
|---|---|
| background | `#181818` |
| surface | `#1e1e1e` |
| surface-elevated, titlebar | `#333333` |
| surface-floating | `#2a2a2a` |
| text-primary / secondary / muted | `#ffffff` / `#e0e0e0` / `#94a3b8` |
| border-default | `#444444` |
| border-subtle | white at 20% |
| success / warning / error / info | `#10b981` / `#f59e0b` / `#ef4444` / `#3b82f6` |

The preview's taskbar and menus are black at 80% opacity. Native needs opaque equivalents first.

Accent variants in the preview are derived from one base: hover is 10% darker, active 20% darker, subtle is the base at 12% opacity. It always puts white text on the accent, which fails contrast for light accents; native should choose the text colour by contrast.

## Size

| Group | Values in px |
|---|---|
| Spacing | 4, 8, 12, 16, 20, 24, 32, 40, 48, 64 |
| Radius | 4, 6, 8, 12, 14; window 8, maximized 0, menu 12, button 5 |
| Type | 11, 12, 14 (base), 16, 18, 22, 28; weights 400, 500, 600 |
| Line height | 1.2, 1.5, 1.75 |
| Bars | top bar 32, bottom bar 48, taskbar 60 |
| Start menu | 330 x 465, icons 39 |
| Window | minimum 152 x 170, default width 520 |

## Motion

100 ms fast, 200 ms normal, 350 ms slow, 500 ms slower; standard easing `cubic-bezier(0.4, 0, 0.2, 1)`. Durations have 0 ms overrides in `motion.css`. Native motion should stay near the fast end.
