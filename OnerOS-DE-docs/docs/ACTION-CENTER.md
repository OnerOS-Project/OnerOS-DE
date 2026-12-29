# Action Center

Design specification. **Only a small first version exists**, called quick actions; see [What exists](#what-exists). That there will be an optional Glass style is agreed (D-019); contents and sizes are proposals.

The action center opens from the status area or the clock in the panel. It makes one thing easy: changing a setting without leaving the current work. It is the same in all three panel layouts.

## What exists

A click on the status icons or the clock opens it, on X11 only:

| Part | How | Condition |
|---|---|---|
| Header | Takes a picture of the screen, into the folder for pictures. The line below the title says whether there is a connection and the battery in percent, or the name and state of what is below the pointer | None |
| Wi-Fi, hotspot | `nmcli` | A wireless device and NetworkManager |
| Bluetooth | BlueZ over D-Bus, or `rfkill` without it. The right button opens the page with devices | A radio |
| Airplane mode | `/sys/class/rfkill`, changed with `rfkill` | A radio, and the right to use `/dev/rfkill` |
| Night light | Warmer colours through RandR; kept as `night-light` in `appearance.conf` | A screen with adjustable colours |
| Power saving | The profile `power-saver` of power-profiles-daemon, through `busctl` | The daemon runs |
| Screen casting | Starts `gnome-network-displays` | It is installed |
| Rotation | Turns the screen by a quarter through RandR, and back | The driver can |
| Do not disturb | Kept as `do-not-disturb` in `appearance.conf`, for notifications and the reminders of the calendar | None |
| Settings | Opens the settings | None |
| Volume and mute | The sound server, see [Sound](#sound). The arrow at the end opens the page with outputs, microphone and programs | PipeWire with `pipewire-pulse`, or PulseAudio |
| Brightness | `/sys/class/backlight`, changed through logind | A built-in screen |
| Clock | Time and full date. A click opens a calendar with the weeks from Monday, today in the accent; arrows, wheel or Page Up and Down turn the months, and a click on the name of the month returns to today. Days with events have a dot, and a line below names those of the chosen day. A double click on the clock or a day, or a click on that line, opens the [calendar](PANEL-AND-DOCK.md) | None |

| Music | Below the clock while there is a player that speaks MPRIS on the D-Bus of the session, such as browsers, VLC or mpv with its plugin: cover, title, artist, position, shuffle, previous, play or pause, next, repeat. A click on the bar goes there. Of several, the one that plays is shown | None. Hidden while the calendar is open if there is no room for both |
| Notifications | Last, while there are any: up to four at once, the wheel shows the others. A click opens what the program offers, or else shows up to six lines of text; the cross removes one, "Wyczyść" all | Room for them; the calendar and the player come first |

- The player is asked by a thread that exists only while the action center is open, so a slow player never holds up the shell. Its time is drawn once a second while it plays. Covers are read from local files only, never from the Internet. Tried with mpv; not with browsers, VLC or Spotify.
- The buttons have a faint light from above and a thin bright edge, in both styles.
- A nested session has a D-Bus of its own: it shows players that were started in it, not those of the desktop around it.
- What is missing is shown muted and says so in the line below the title.
- A session that runs in a window must not change the computer below it. There every switch and slider can be tried, but those of the computer change nothing; the line below the title says that it is a preview.
- With less than about 600 pixels of height, the calendar takes the place of the sliders and its weeks move closer together.
- Suspend, restart, power off and log out are in the start menu ([PANEL-AND-DOCK.md](PANEL-AND-DOCK.md)).
- The values follow changes from elsewhere at once, except those that nobody announces: brightness changed by other programs and the state of all radios are read when the action center or the settings open, the battery also once a minute.
- The shell never waits for programs or services. A thread talks to NetworkManager, BlueZ and logind over the D-Bus of the computer, another one to the sound server. Both sleep until something happens.

## Sound

`oneros-panel` speaks the native protocol of PulseAudio (version 13, records of a few hundred bytes), which PipeWire answers through `pipewire-pulse`. No program has to be started and no crate was added. It looks for the server at `PULSE_SERVER` or in `XDG_RUNTIME_DIR`; if it ends, it is looked for again after 1, 2, 4 and up to 32 seconds, and then when somebody uses the volume.

- The page "Dźwięk" of the settings has the output and the input to use, their volume and mute, and the volume of every program that plays or records sound through an output.
- Our volumes end at 100%. What another program made louder is shown and stays until it is changed. The balance of the channels is kept.
- Not there: profiles and ports of a sound card, such as HDMI or the headset mode of Bluetooth headphones, choosing an output for one program, and a level meter. Plain ALSA without a server is not supported.
- Tried on x86_64 with PipeWire 1.6 and PulseAudio 17, both with virtual outputs in a nested session and without access to a sound card; not with real speakers.

## Bluetooth

The page "Bluetooth" of the settings has the switch, the devices that are paired with their state and battery, and a search for new ones.

- The search ends after a minute, or when pairing begins. Devices without a name are left out.
- Pairing asks whether both devices show the same number, shows a number to type on a keyboard, and gives `0000` to old headphones. We answer such questions only for the device the user has chosen, and only while it is being paired. Requests that come from another device by itself are refused; programs such as Blueman can still handle them.
- A device that was paired may connect by itself from then on.
- Not there: sending files, several adapters (the first one is used), names of devices that can be changed.
- Tried with a stand-in for BlueZ on a private D-Bus; not with a real radio.

## Keys for volume and light

The keys of keyboards for volume, mute, microphone, brightness of the screen and light below the keys work everywhere. A card in the middle of the monitor with the pointer shows what changed: icon, name, percent and a bar. It stays for 1.5 seconds, takes no clicks and no keyboard, and is left out while the action center is open, which shows the same.

- One press is 5%, or one step of a light that has fewer. The screen never gets completely dark. Louder also ends mute.
- The window manager hears the keys and tells the panel ([WINDOW-MANAGER.md](WINDOW-MANAGER.md)). On a locked screen the lock does that; then the keys work, but nothing shows.
- Some notebooks change the light below the keys, or the brightness, in their firmware without telling anybody. Then no card appears.
- The light goes through logind. Monitors on a cable have no brightness here; that would need DDC.
- Tried with stand-ins for logind and the files of the kernel; not on a real notebook.

## Notifications

`oneros-panel` takes them as `org.freedesktop.Notifications` (version 1.2 of the specification) on the D-Bus of the session, from a thread that sleeps until something comes. If another program has that name already, it keeps it, and the log says so.

- Up to three appear below the search field, above other windows, without taking the keyboard: picture, title, up to three lines of text, up to three buttons and a cross. The pointer on them stops their time.
- They stay for the time in the settings, "Powiadomienia" (`notice-time`, 2 to 60 seconds, 6 by default), unless the program names another. Critical ones have a line in the accent colour and stay until they are closed.
- Then they wait in the action center, at most 50 and only until the panel ends. The same list opens from the bell in the dock. A dot beside the clock and one at the bell say that there are some nobody has seen. Those that a program marks as transient are not kept.
- "Do not disturb" sends them there at once, except critical ones. While it is on, the bell in the dock turns into its icon, a circle with a line. On a locked screen none appear, critical ones included.
- Pictures come from the message, a local file or the icon theme, never from the Internet, and are made small at once. Markup is left out, because we do not offer it.
- Offered: `actions`, `body`, `icon-static`, `persistence`. Not offered: sounds, links, text fields for an answer.
- Tried with `gdbus` in a nested session on x86_64; not with browsers, mail programs or a second notification service. They also appear above films and games in fullscreen, which may disturb.

## Contents

| Part | Contents |
|---|---|
| Header | Title, edit toggles, open settings |
| Toggles, 5 by 2 | Wi-Fi, Bluetooth, airplane mode, night light, power saving, screen casting, rotation, hotspot, do not disturb, all toggles |
| Sliders | Volume, brightness |
| Clock | Time and full date, without seconds |
| Media | Cover, title, artist, position, playback buttons; only while a player is running |

A toggle whose hardware or service is missing is muted and says so, so that the places stay the same. Users choose which toggles appear and in what order.

Wi-Fi and Bluetooth open a second surface to the left, with a switch, a list and a link to the settings. Wi-Fi has a search field. Networks show whether they are protected in the list itself.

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
| Surface | `#1c1e24` | `#15171c` over the blurred background; opacity set by the user |
| Card | `#2a2d36` | White at 7% |
| Border | `#3a3e49` | White at 26% |
| Muted text | `#a3adbd` | `#c3cad6` |

### Amount of Glass

Users set 0 to 100% (D-020); the proposed default is 50%. 0% is fully opaque. 100% is the most transparent setting that keeps muted text at 4.5:1 or better on the current wallpaper, so the same percentage looks different on different wallpapers:

    opacity = 1 - amount * (1 - minimum opacity)

The minimum comes from the brightest part of the blurred wallpaper, found once when the blurred copy is made. It is never below 40%, so that a surface stays distinct from the wallpaper. Calculated from browser renderings of the supplied wallpapers:

| Wallpaper | Minimum opacity |
|---|---|
| `lake-sunset` | 59% |
| `aurora` | 60% |
| `misty-forest`, `dunes` | 78% |
| `hills`, `graphite` | 40% |
| Plain white, the worst case | 80% |

These values hold for a surface over the wallpaper only. Where real windows are blurred instead, which is possible on Wayland, the 80% must be used.

How Glass can stay affordable:

- **X11:** there is no compositing manager (D-016), so a surface cannot see the windows below it. It can use a copy of the wallpaper, blurred once and kept, which makes opening it as cheap as an opaque surface but shows only the wallpaper. The copy costs memory; a quarter of the resolution is enough for a blurred picture.
- **Wayland:** our compositor can blur what is really below, at a cost on every change beneath. The blurred wallpaper is the cheaper choice there too.
- Glass switches itself off in the Legacy profile and whenever memory for the copy is lacking.

None of this has been measured.

## Cost

- No work while closed: values are read when it opens, then follow events.
- The time of the player moves once a second, and only while the action center is open and something plays.
- Searching for Bluetooth devices and networks stops when the surface closes.

## Open points

- Where the data comes from: NetworkManager, BlueZ, PipeWire or PulseAudio and UPower are the likely sources, mostly over D-Bus. None is chosen, and each must be optional.
- Whether it belongs to the panel's process.
- Night light, casting and rotation differ between X11 and Wayland. They exist for X11 only.
- Whether to show the weather, which needs a network service and a location.
