# Panel and Dock

Design specification. **Nothing here is implemented yet.** The three layouts are agreed (D-017); sizes, colours and details are proposals until tried in the native version.

## Layouts

One setting selects the layout. The same components draw all three; only arrangement and tokens differ.

| | `dock` (default) | `taskbar` | `oneros-2026` |
|---|---|---|---|
| Top panel | Workspaces, window title, status, clock | Same | Workspaces, search field in the centre, status, clock |
| Bottom | Dock in the centre, touching the screen edge | Bar across the full width | Floating dock, 8 px above the edge |
| Shows | One icon per application | One button with a title per window | One monochrome icon per application |
| Launcher | At the left end of the dock | At the left end of the bar | Four dots in the accent colour |
| Also contains | | | Show desktop, notifications |

`oneros-2026` follows the Web Preview layout of that name, with these differences: menus are opaque, because text over a transparent menu is hard to read; the green accent is used throughout; there are workspaces in place of the weather, which would need a network service.

## Sizes

Logical pixels. The small sizes apply on screens up to 800 pixels wide or 600 high.

| | `dock` | `taskbar` | `oneros-2026` |
|---|---|---|---|
| Panel | 32, small 28 | 32, small 28 | 40, small 36 |
| Dock or bar | 48, small 40 | 48, small 40 | 50, small 44, plus 8 below |
| Application icon | 32, small 24 | 24 | 20, small 18 |
| Search field | | | 354 wide, small 260 |

Text is 13 px. On small screens the date is shortened or left out. Panel and dock reserve their full height across the monitor, so maximized windows never lie under them.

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

## Open points

- Rounded corners without a compositing manager on X11 have jagged edges. The floating dock may need square corners there.
- `oneros-2026` also has its own window frames, with centred titles and a dark title bar. `oneros-wm` has one style so far.
- Where the setting is stored; there is no configuration system yet.
- Which processes to use: panel and dock together or apart.
- How to draw text and icons.
