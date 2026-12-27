# Action Center

Design specification. **Nothing here is implemented yet.** That there will be an optional Glass style is agreed (D-019); contents and sizes are proposals.

The action center opens from the status area or the clock in the panel. It makes one thing easy: changing a setting without leaving the current work. It is the same in all three panel layouts.

## Contents

| Part | Contents |
|---|---|
| Header | Title, edit toggles, open settings |
| Toggles, 5 by 2 | Wi-Fi, Bluetooth, airplane mode, night light, power saving, screen casting, rotation, hotspot, do not disturb, all toggles |
| Sliders | Volume, brightness |
| Clock | Time and full date, without seconds |
| Media | Title, artist, position, playback buttons; only while a player is running |

A toggle whose hardware or service is missing is left out, not shown disabled. Users choose which toggles appear and in what order.

Wi-Fi and Bluetooth open a second surface to the left, with a switch, a list and a link to the settings. Wi-Fi has a search field. Networks show whether they are protected in the list itself.

A notification appears below the search field, with a picture, two lines of text, its age and a close button.

## Sizes

Logical pixels: action center 352 wide, second surface 320, notification 360; 8 from the panel and the screen edge, 14 padding, corner radius 14. Toggles are 52 high, sliders 44, list rows 40 or more.

On small screens the clock is left out, because the panel shows it. Wi-Fi and Bluetooth then replace the contents of the action center, with a button to go back. With less height still, the contents scroll.

## Input

- Tab moves between groups, arrow keys within one. Space or Enter toggles; Left and Right move a slider by 5.
- Esc closes the second surface first, then the action center, and the focus returns to the window. A click outside closes both.
- Every icon button has a name, shown as a tooltip and given to screen readers.
- A toggle that is on has an accent fill and a dark icon; one that is off has a dark fill, a border and a light icon.

## Styles

| | Opaque (default) | Glass (option) |
|---|---|---|
| Surface | `#1c1e24` | `#15171c` at 80% over the blurred background |
| Card | `#2a2d36` | White at 7% |
| Border | `#3a3e49` | White at 26% |
| Muted text | `#a3adbd` | `#c3cad6` |

The 80% is a lower limit, not a matter of taste: even on a white wallpaper it leaves muted text with a contrast above the required 4.5:1 (calculated).

How Glass can stay affordable:

- **X11:** there is no compositing manager (D-016), so a surface cannot see the windows below it. It can use a copy of the wallpaper, blurred once and kept, which makes opening it as cheap as an opaque surface but shows only the wallpaper. The copy costs memory; a quarter of the resolution is enough for a blurred picture.
- **Wayland:** our compositor can blur what is really below, at a cost on every change beneath. The blurred wallpaper is the cheaper choice there too.
- Glass switches itself off in the Legacy profile and whenever memory for the copy is lacking.

None of this has been measured.

## Cost

- No work while closed: values are read when it opens, then follow events.
- The media position moves once a second, and only while the action center is open and a player is running.
- Searching for Bluetooth devices and networks stops when the surface closes.

## Open points

- Where the data comes from: NetworkManager, BlueZ, PipeWire or PulseAudio, UPower and MPRIS are the likely sources, mostly over D-Bus. None is chosen, and each must be optional.
- Whether it belongs to the panel's process.
- Night light, casting and rotation differ between X11 and Wayland, and may not be possible on both.
- Whether to show the weather, which needs a network service and a location.
