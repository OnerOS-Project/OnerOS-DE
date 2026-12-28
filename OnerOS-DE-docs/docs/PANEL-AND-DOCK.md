# Panel and Dock

Design specification. **Of all this, only the layout `oneros-2026` exists, on X11.** The three layouts are agreed (D-017); sizes, colours and details are proposals until tried in the native version.

## Layouts

One setting selects the layout. The same components draw all three; only arrangement and tokens differ.

|  | `oneros-2026` (default) | `dock` | `taskbar` |
|---|---|---|---|
| Top panel | Workspaces, search field in the centre, status, clock | Workspaces, window title, status, clock | Same |
| Bottom | Floating dock, 8 px above the edge | Dock in the centre, touching the screen edge | Bar across the full width |
| Shows | One monochrome icon per application | One icon per application | One button with a title per window |
| Launcher | Four dots in the accent colour | At the left end of the dock | At the left end of the bar |
| Also contains | Icons of programs, show desktop, notifications |  |  |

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

- A click starts the application, activates its window, or minimizes it if it is active. Resting the pointer on it shows small pictures of its windows.
- The middle button opens a new window. The right button opens a menu: windows, pin or unpin, close.
- Buttons at a screen edge react up to the last pixel, except in the floating dock.
- Workspaces: a click switches, the wheel moves to the next one.
- The status area and the clock open the [action center](ACTION-CENTER.md). Lock, log out and power off are in the launcher.
- Every element can be reached with Tab and arrow keys, and Esc returns the focus to the window.

## Start menu

Opens above the dock from the four dots, 420 wide: a field that filters the applications while typing, a row of categories, the list of applications and a bottom bar.

- **Categories:** All, Internet, Office, Graphics, Multimedia, Games, Tools and System, but only those that have an application. The row scrolls with the wheel or the arrows at its ends; the left and right keys and Tab go through it. A second click on the chosen one returns to All. An application can be in several. If the text only matches in other categories, a row offers the whole list.

- **Quick launch:** the left end of the bottom bar holds up to five applications, as 15 px icons in one colour; each button is 40 by 44. White is the default; the settings can switch them to the accent. A pin beside each application in the list adds or removes it. With five pinned, the other pins are dimmed and their tooltip says why.
- **Account and power:** two buttons at the right end open a small list above them: lock, switch user, log out, and suspend, restart, power off. Everything but locking asks first, with a larger icon, the number of open windows, Cancel and the name of the action. The rest of the menu is dimmed meanwhile. Esc, a click beside it or on the same button goes back.
- The first match is highlighted. Letters without accents also find accented ones: "siec" finds "Sieć".
- The field is for applications only and says so ("Znajdź aplikacje"). While it holds a text, a last row, "Szukaj wszędzie", takes that text to the search.

## Search

Opens below the search field, arranged like a file manager's search (D-033):

- The field in the panel is the only one. While the search is open it has an accent border, a cursor and a cross, and its hint names the scope. The window has a field of its own only where the panel has no room for text, as in the layouts `dock` and `taskbar`.
- At the top the scopes All, Applications, Files and Settings, and at the right the number of results in the chosen one.
- Before the first letter there are no results but three examples to click, and at the bottom what the keys do. The window keeps its size, so nothing jumps while typing.
- Results on the left, the selected one in the accent colour; on the right, in the middle, its icon, name, kind, date, the first lines of a text file and an Open button.
- At the bottom, the path to the selected item, such as Applications › Files.
- "Aplikacje" and "Ustawienia" list everything before anything is typed. "Wszystko" and "Pliki" show examples until then.
- Arrow keys select, Tab changes the scope, Enter opens. Esc, the cross or a click elsewhere closes the search and clears the field. Up and down wrap around.

It is 712 wide and fits an 800 by 600 screen. Start menu, search and action center replace each other; only one is open at a time.

There is no index, which would cost memory and disk activity. A thread looks at the names in the home directory while someone is searching, from two characters on, and ends with the search. It skips hidden folders, does not follow links, and stops after 200 results or 300,000 names. Whether to add an index is open.

## Cost

- Opaque surfaces with 1 px borders. No blur, shadows or gradients in any layout.
- No animation while idle. The clock wakes once a minute, without seconds.
- Only the changed button is redrawn.

## Implemented: `oneros-panel`

`oneros-panel [--scale N] [--appearance FILE] [--open displays]` draws the panel, dock and start menu of `oneros-2026` on X11.

| | Works | Missing |
|---|---|---|
| Panel | Workspaces with click and wheel, clock; the search field opens the search, the status icons show the network, the volume, and the battery if there is one; they and the clock open the [quick actions](ACTION-CENTER.md) | — |
| Search | All four scopes, preview with the first lines of text files, the default application for files | Pictures in the preview, sorting files |
| Dock | Start and switch to applications, minimize, windows without an own entry, pinning, changing the order by dragging, pictures of windows | Tooltips, keyboard use, show desktop |
| Start menu | Typing, arrow keys, wheel, scroll bar, categories, quick launch with up to five pins, [lock](LOCK-SCREEN.md), log out, suspend, restart and power off with a question | Switch user, which is on the lock screen, pinning by keyboard, accent-coloured quick launch |
| All | Opaque and Glass, accent, scale, change of resolution | Other layouts, Wayland |

**Dock:** a click starts the application, switches to its window, or goes on to its next window; a click on the active window, if it is the only one, minimizes it. The middle button always opens a new window.

A right click opens a menu: new window, pin or unpin, and close all windows. Pinned applications are kept in `~/.config/oneros/dock.conf`, one name per line, in the order of the dock. Dragging an icon changes the order; a running program that is dragged between pinned ones gets pinned. Without this file the dock shows the first installed file manager, browser, mail program and text editor, and `xterm`. Programs without a `.desktop` file cannot be pinned.

**Bell:** at the right end of the dock, behind a line. A dot in the accent says that there are notifications nobody has seen. A click opens the list of the [action center](ACTION-CENTER.md) by itself, with up to eight at once, or says that there are none.

**Icons of programs (tray):** left of the status icons in the panel, 18 px and 26 apart; the search field makes room. Up to eight are shown, three on small screens; an arrow leads to the rest by name. A dot marks those that want to be looked at.

- `oneros-panel` is both watcher and host of `org.kde.StatusNotifierItem`, which GTK programs reach through AppIndicator and Qt, Electron and KDE programs by themselves. Programs of the older XEmbed protocol do not appear. If another program is the watcher already, it stays so, and the log says so.
- A click uses the icon, or opens its menu if it has nothing else; the middle button and the wheel are passed on; the right button opens the menu. Menus (`com.canonical.dbusmenu`) are drawn by us, with check marks and entries that are off, but without pictures and shortcuts. What is inside an entry replaces the menu and has a way back; long ones have several pages. Programs without such a menu draw their own.
- Pictures come from the icon theme, from the folder that a program names, or from the message, and are made small. Icons for any background (`-symbolic`) are drawn light.
- A thread waits for programs, never the shell. A menu that takes longer than two seconds is not shown. A program that keeps changing its icon is asked at most four times a second. At most 32 icons and 300 entries of a menu are taken.
- Tried in a nested session on x86_64 with a GTK program that uses AppIndicator and with one written for the test, not yet with everyday programs. Moving an icon and choosing which are shown are missing.

**Pictures of windows:** resting the pointer on a running application for 0.3 s shows a small picture of each window. A click switches to the window; the cross or the middle button closes it. The pictures here, in the switcher, the overview and the offer for a free half are taken when they are shown, also of windows that others cover, and do not move after that. A hidden window shows what it did when it was hidden. One that was never shown, because it started minimized, has only an icon. Under another window manager only the active window can be read.

**Switcher:** shows what Alt+Tab and Super+Tab go through, with the picture, the name and the number of windows of each application. The window manager has the keyboard and says what is chosen ([WINDOW-MANAGER.md](WINDOW-MANAGER.md)); a click chooses too. What does not fit on the screen scrolls with the choice.

**Overview:** Ctrl+Alt+Tab, Alt+Super+Tab, or a double click on the number of the current workspace covers everything below the panel with the workspaces at the top and the windows of one of them in a grid. The arrow keys and Tab choose, Enter opens, Esc or a click beside the windows leaves. Pointing at a window shows its cross. A click on a workspace or its number shows its windows, a second one goes there. It uses the same pictures as the dock, so they may be old. A window can be dragged onto a workspace; Shift+1…4, with or without Super, sends the chosen one there.

**Applications** come from `.desktop` files and get our line icon if their category has one, or else their icon from the installed themes, or else their first letter. The window manager starts them ([WINDOW-MANAGER.md](WINDOW-MANAGER.md)), never through a shell. Pins are kept in `~/.config/oneros/pins.conf`, one name per line. Names and descriptions use the system language; the shell itself speaks only Polish so far.

**Desktop menu:** a right click on the desktop offers New file, New folder, Open terminal and Personalization, which opens the settings at their first page, and in a nested session (`ONEROS_NESTED` is set) Quit, which ends it at once. New files go to the desktop folder of `user-dirs.dirs`, or `~/Desktop`, and never replace anything. A short notice names the place.

**Desktop icons:** the desktop shows the files of that folder in columns from the top left: programs, folders, then other files. A double click opens them, files and folders with their default application. The folder is watched, so changes appear after a moment without polling; if the folder itself is missing at start, it is noticed once the shell creates something in it, or after a restart.

- Icons can be dragged anywhere. With "Układaj ikony w siatce" (`desktop-grid = on`, the default) one goes to the free cell that is closest; without it, it stays where it was dropped. From then on all icons keep their places, in `~/.config/oneros/desktop.conf`; "Uporządkuj ikony" in the menu of the desktop forgets them. On a smaller screen they move inside. Only one icon at a time can be dragged, and not into a folder or a window.
- "Zmień nazwę" gives a file or folder another name, also another ending. Nothing is overwritten. The name of a program comes from inside its file, so it has no such entry.
- `.desktop` files show the name and the icon of their program. The icon comes from `Icon=`: PNG and SVG files in the theme chosen for GTK, `hicolor`, then all other themes, then `pixmaps`. `index.theme` is not read. Without a picture, the line icon of the category or the first letter stands in. SVG files are drawn once by `resvg` (Rust, Apache-2.0 or MIT, on the same `tiny-skia`), without text, embedded pictures and compressed files. They cannot load other files.
- A `.desktop` file could start anything, so it only does if it is executable or starts the same command as an installed application. Others keep their file name, and their menu offers to allow them, which makes the file executable.
- "Dodaj do pulpitu" in the menu of an application, in the dock or by a right click in the start menu, puts a link on the desktop. The start menu stays open below that menu. "Usuń z pulpitu" is offered for links only and never removes a real file.
- Each icon is a small window of the type desktop. The server keeps its picture, so an exposed icon needs no work from the panel. Icons that do not fit on the screen are not shown.
- Not there yet: selecting several, deleting real files, opening with another application, and the keyboard.

**Settings** are an ordinary window with a frame (D-038), so they appear in the dock and take part in switching and snapping. They open from the start menu, the search, the menu of the desktop and the action center. The pages are at the left below a field that finds them, also by further words; typing always goes there. Back and forward go through the pages that were open.

| Page | Contents |
|---|---|
| Appearance | Style, amount of Glass, accent, window frames |
| Wallpaper | The supplied wallpapers, fit |
| Windows | Snapping, what Alt+Tab shows |
| Displays | Arrangement of the monitors, resolution, refresh rate, rotation, main monitor, profiles |
| Network | State; Wi-Fi switch where it can be changed |
| [Bluetooth](ACTION-CENTER.md#bluetooth) | Switch, devices, search, pairing |
| [Sound](ACTION-CENTER.md#sound) | Output, microphone, volume of programs |
| Lock screen | When to lock ([LOCK-SCREEN.md](LOCK-SCREEN.md)) |
| Screensaver | When it starts, what it shows, "Testuj" |
| About | The computer, and the memory and processor time that our own processes in this session take. Measured every two seconds, only while this page can be seen; shared memory is divided among its users |
| Keyboard | List of the shortcuts, which cannot be changed yet |
| About | Version, system, processor, memory |

Only settings that work are shown, so there are fewer pages than in the design. The window belongs to the panel's process, which has the fonts and settings loaded already; if the panel crashes, it closes. It is never Glass.

A choice applies at once: the panel writes `appearance.conf`, keeping comments, and sends the client message `_ONEROS_APPEARANCE_CHANGED` to the root window. The window manager and wallpaper then read the file again; other programs may listen too. An own colour or picture still has to be entered in the file.

**Displays** is the exception: changes are planned first, and "Zastosuj" beside the title uses them.

- The monitors are drawn as they are arranged and can be dragged, or moved to a side of the others with the arrow keys. They always touch and never overlap, so the pointer reaches each one; edges that are nearly in line meet. The white bar marks the main monitor.
- Afterwards the page asks whether to keep the arrangement. Without an answer the former one comes back after 15 seconds, also if the window was closed. A failed change is undone at once.
- "Taki sam" shows the same on all monitors, in the largest size they share, if possible without exceeding what one of them recommends.
- A profile stores an arrangement under a name. It can be used while exactly its monitors are connected. They are recognized by maker, product and serial number, not by the connector; monitors that do not tell these are known by their connector.
- What was kept last with the same monitors returns by itself at the start of a session and when a monitor is connected. A monitor that was never seen is turned on at the right of the others. All of this is in `~/.config/oneros/displays.conf`.
- **Several monitors** show only the first, the same, one large desktop, or only the second. Win+P offers the same in a translucent bar in the middle of the screen: Win+P again or the arrows choose, Enter or a click uses it at once and remembers it. There is no question afterwards, because the same keys lead back even where nothing can be seen. The first is the monitor that is built in, if there is one.
- **Profiles** can be loaded with "Wczytaj" whenever the monitors they were stored with are connected.
- **Sizes:** besides the modes of the monitor, the usual ones up to its largest are offered, such as 1920 × 1080 on a 4K monitor. "Własna…" takes any size and rate, such as `1920x1080@75`. Their timings follow CVT 1.1 (`oneros-core/src/timing.rs`), with little blanking except on analogue cables, and are given to the server when "Zastosuj" is pressed. The driver may refuse them. A typed size that is larger than all of the monitor's own does not return by itself at the next start.
- **Rotation** takes the largest size that fits when the server has no room for the present one turned, as in a nested window, and says so.
- **Scale** of the interface, 100 to 200% (`scale` in `appearance.conf`), for all monitors together. Our applications and window frames follow at once; the panel starts anew in the same process and opens this page again; the lock screen follows when it is shown. GTK gets `Xft/DPI` through XSETTINGS, and Qt and terminals `Xft.dpi` in the X resources; programs that run already may need a restart. Corners of windows do not grow.
- Not there yet: a scale for each monitor, and a choice of the monitor for windows of an application.

**Out of the way:** panel and dock can each stay visible, avoid windows (`overlap`: they leave while a window reaches into their place), or always hide (`always`). The pointer at their edge of the screen brings them back, and so does a menu that belongs to them; 0.3 seconds after the pointer has left they go again. Windows then get the whole screen. Not above a fullscreen window. The choice is on the page "Okna".

**Animations:** panel and dock slide for 160 ms, the start menu, search, action center and notices for as long, the calendar fades. Only the window moves, its content is not drawn again. Icons of the dock grow and rise a little below the pointer, and pages of the settings fade into each other; these are drawn for every step. Afterwards nothing runs. `animations = off` turns all of it off. Growing icons have their own settings on the page "Okna": on or off (`dock-zoom`), by how much (`dock-zoom-size`, 0 to 60%, 20 by default) and for how long (`dock-zoom-time`, 0 to 1000 ms, 160 by default). With `animations = off` they grow at once. Closing, context menus, the overview and windows are not animated.

**Icons:** our own line symbols come first, then the icon of the theme, then a letter. "Najpierw ikony z paczki" (`theme-icons = on`) puts the theme first for programs that are not ours: in the dock, the menus, Finder and the task manager. Our own applications, and the folders and files they show, keep our symbols until "Także aplikacje OnerOS" (`theme-own-icons = on`). The page "Ikony" lists the installed themes with some of their icons; GTK and Qt applications get the same theme. `icons = automatic` takes the theme chosen for GTK, or else Papirus-Dark. A theme is searched together with those it names in `Inherits`, then hicolor, then all others. Lookup and drawing are in `oneros-icons`.

**Workspaces:** the dock shows the running applications of the current workspace, besides the pinned ones. "Pokazuj aplikacje z innych pulpitów" on the page "Okna" (`dock-all-workspaces = on`, off by default) adds those of all others.

**Several monitors:** panel and dock are on the main one. "Także na pozostałych ekranach" on the page "Ekrany" adds either of them, or both, to all others (`panel-everywhere`, `dock-everywhere`, off by default). They show the same everywhere. Menus open where they are clicked; Win+S and the overview open where the pointer is, if there is a panel. Desktop icons stay on the main monitor. Monitors that show the same picture count as one. Tried with two virtual monitors in Xvfb. The rules for arrangements are in `oneros-core`, without a display server; RandR (1.5 or later) is used in `oneros-x11`. Tried with two monitors of a sealed Xorg with the driver `dummy`, and rotation in Xephyr, not on real monitors. Connecting and unplugging real ones is untried.

**Log out** sends SIGTERM to the session manager, which the panel knows by `ONEROS_SESSION_PID` and only trusts if it is its own parent. Without a session, and for power in a nested one, the entry is dimmed and says why.

**Calendar** is an ordinary window like the settings (D-041), in the start menu and from the clock in the action center. It shows the days of a month, or after a click on the title 12 or 6 months at once, then 12 years, then days again. The wheel, Page Up and Down turn the pages, the arrow keys choose a day, Home is today. Sundays and Polish public holidays have the accent colour.

- At the right are the events of the chosen day. Typing `18:00 kino` and Enter adds one that lasts an hour, with a reminder 10 minutes before; without a time it lasts the whole day. A double click on a day, or Enter without text, opens a card with name, day, hours and reminder.
- Events are kept in `~/.local/share/oneros/calendar.ics` in the format iCalendar. What we do not understand in that file stays as it is, and a file that cannot be read is not overwritten. Of a series only the first event is shown, and it cannot be removed here. Named time zones are taken for the local one. Events cannot be edited yet, only removed and added again.
- A reminder appears below the panel, above other windows, without taking the keyboard. A click opens the day, the cross closes it. "Do not disturb" in the action center holds reminders back. After the shell restarts, reminders of events that have not begun yet appear again. For events without a time, the day begins at 8:00.
- A new layout fades in for 150 ms, then nothing is drawn.

**Glass** shows the wallpaper behind the surface, not the windows, because there is no compositing manager. The rounded corners of dock and menus are cut off with the SHAPE extension, so whatever lies behind shows there.

**One process:** panel, dock and start menu share one process, so that fonts are loaded once and there is one connection to the display. If it crashes, all three return together (D-022).

`oneros-draw` holds the drawing code for all shell components, and `oneros-ui` colours, keys, timers, dates and simple controls. Neither knows about X11, and nor do the surfaces of the panel: X11 is confined to `oneros-x11`, which also opens popups and reads keys, and to `x11.rs` and `x11/` in the panel.

The appearance is read at start from `$XDG_CONFIG_HOME/oneros/appearance.conf`, or `~/.config/oneros/appearance.conf`:

    accent = #47b895
    style = opaque
    glass = 50
    wallpaper = lake-sunset
    fit = fill
    frames = large
    switcher = workspace
    snapping = on
    desktop-grid = on
    night-light = off
    do-not-disturb = off
    notice-time = 6
    animations = on
    icons = automatic
    theme-icons = off
    theme-own-icons = off
    panel-hiding = never
    dock-hiding = never
    dock-all-workspaces = off
    dock-zoom = on
    dock-zoom-size = 20
    dock-zoom-time = 160
    lock-after = 10
    lock-on-sleep = on
    lock-desktops = off
    saver-after = 5
    saver = clock

A missing file means the defaults. A mistake is reported with its line, and the defaults are used, so the panel always appears. `style = glass` needs `oneros-wallpaper`; without it, surfaces are opaque. `oneros-wm` takes the accent from the same file.

`make test-panel` checks the panel in a nested session, `make test-run` also the dock and start menu. Measured on x86_64, release builds: 5.0 MB (PSS) with Glass at 1280 by 800, 5.5 MB after the menu has been open; ready within 52 ms, no wakeup within a minute and one when the minute changes. The menu appears about 0.1 s after the click. The timer follows the system clock, so the time is right at once after sleep or a clock change; that has not been tested on real hardware.

## Drawing: prototype P1

P1 draws the `oneros-2026` panel on X11 with `tiny-skia` 0.12 (shapes) and `cosmic-text` 0.19 (text), on the CPU. `make test-prototypes` repeats its checks. The choice of these libraries is agreed (D-018).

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

- The window frames of `oneros-2026`, in three sizes, are the only ones so far. Whether the other layouts need their own is open.
- Where the layout setting is stored.
- How to support screen readers.
