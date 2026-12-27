# Panel and Dock

Design specification. **Only a prototype of the panel exists.** The three layouts are agreed (D-017); sizes, colours and details are proposals until tried in the native version.

## Layouts

One setting selects the layout. The same components draw all three; only arrangement and tokens differ.

|  | `oneros-2026` (default) | `dock` | `taskbar` |
|---|---|---|---|
| Top panel | Workspaces, search field in the centre, status, clock | Workspaces, window title, status, clock | Same |
| Bottom | Floating dock, 8 px above the edge | Dock in the centre, touching the screen edge | Bar across the full width |
| Shows | One monochrome icon per application | One icon per application | One button with a title per window |
| Launcher | Four dots in the accent colour | At the left end of the dock | At the left end of the bar |
| Also contains | Show desktop, notifications |  |  |

`oneros-2026` follows the Web Preview layout of that name, with these differences: menus are opaque, because text over a transparent menu is hard to read; the green accent is used throughout; there are workspaces in place of the weather, which would need a network service.

## Sizes

Logical pixels. The small sizes apply on screens up to 800 pixels wide or 600 high.

|  | `oneros-2026` | `dock` | `taskbar` |
|---|---|---|---|
| Panel | 40, small 36 | 32, small 28 | 32, small 28 |
| Dock or bar | 50, small 44, plus 8 below | 48, small 40 | 48, small 40 |
| Application icon | 20, small 18 | 32, small 24 | 24 |
| Search field | 354 wide, small 260 |  |  |

Text is 13 px. The interface font is the first installed one of Segoe UI, Roboto, Oxygen, Ubuntu and Cantarell, then any sans-serif; the monospace font, of SF Mono, Fira Code, Cascadia Code, Menlo, Monaco and Consolas. Only freely licensed ones can be shipped: Roboto and Fira Code are the intended defaults. On small screens the date is shortened or left out. Panel and dock reserve their full height across the monitor, so maximized windows never lie under them.

## States of an application

| State | Shown by |
|---|---|
| Pinned, not running | No mark |
| Running | Short line below the icon |
| Several windows | Two lines |
| Active | Long accent line and a lighter background |
| Minimized | Hollow line |
| Needs attention | Badge with "!" |
| Pointer over it | Lighter background, no magnification |
| Keyboard focus | White 2 px frame |

No state relies on colour alone.

## Behaviour

- A click starts the application, activates its window, or minimizes it if it is active. With several windows a click opens a list of them.
- The middle button opens a new window. The right button opens a menu: windows, pin or unpin, close.
- Buttons at a screen edge react up to the last pixel, except in the floating dock.
- Workspaces: a click switches, the wheel moves to the next one.
- The status area opens quick settings: network, volume, brightness, lock, log out, settings, power off. The clock opens a calendar.
- Search covers applications and settings. Arrow keys select, Enter opens, Esc closes.
- Every element can be reached with Tab and arrow keys, and Esc returns the focus to the window.

## Cost

- Opaque surfaces with 1 px borders. No blur, shadows or gradients in any layout.
- No animation while idle. The clock wakes once a minute, without seconds.
- Only the changed button is redrawn.

## Drawing: prototype P1

P1 draws the `oneros-2026` panel on X11 with `tiny-skia` 0.12 (shapes) and `cosmic-text` 0.19 (text), on the CPU. `make test-prototypes` repeats its checks. The choice of these libraries is a **candidate**, not a decision.

Measured on x86_64 under Xvfb at 1280x400, release builds, files already in the disk cache:

| | x86_64 | x86 32-bit |
|---|---|---|
| Memory (PSS) | 4.0 MB; 4.4 MB at scale 2 | 5.9 MB; 6.3 MB at scale 2 |
| of which private data | 0.8 MB; 1.2 MB | 0.7 MB; 1.0 MB |
| Start until drawn | 40–70 ms | 40–71 ms |
| of which drawing | 2–3 ms | 3–4 ms |
| Program size | 3.7 MB | 3.7 MB |

- One wakeup per minute, for the clock. None in between.
- Polish text is correct, and scale 2 is sharp. No OpenGL library is loaded.
- 65 crates including our own, all in Rust and under permissive licences; none needs C++.
- Most of the start-up time is the external program `fc-list`, used to find the font. On a system with 170 font faces, registering all of them inside the process took 11–39 ms, plus about 10 ms for the first frame, and cost 0.3–0.5 MB more. It also allows fallback to other scripts, so it is the better default.

The 32-bit build ran on a modern 64-bit processor. Its Rust target requires SSE2, so this says nothing about processors older than the Pentium 4. Not tested: ARM, legacy hardware, start-up from a slow disk, Wayland, emoji, right-to-left text, changes of screen size.

For comparison, GTK and Qt would bring ready-made controls and accessibility support, which we would have to build ourselves. Their cost was not measured here. Qt is C++ and conflicts with D-002.

## Open points

- Rounded corners without a compositing manager on X11 have jagged edges. The floating dock may need square corners there.
- `oneros-2026` also has its own window frames, with centred titles and a dark title bar. `oneros-wm` has one style so far.
- Where the setting is stored; there is no configuration system yet.
- Which processes to use: panel and dock together or apart.
- Whether to adopt the drawing libraries of prototype P1, and how to support screen readers with them.
