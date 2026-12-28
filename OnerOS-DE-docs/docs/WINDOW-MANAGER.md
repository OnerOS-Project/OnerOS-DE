# X11 Window Manager

`oneros-wm` manages windows in the X11 session (D-016). This describes what is implemented.

The rules for focus, stacking, workspaces, placement and panel space live in `oneros-core` (`desktop`, `geometry`) and know nothing about X11, so that the Wayland compositor can use them too. `oneros-wm` translates between them and the X server.

## Using it

| Shortcut | Action |
|---|---|
| Alt+Tab, Alt+Shift+Tab | Switch applications, most recently used first |
| Super+Tab, Super+Shift+Tab | Switch the windows of the current application |
| Ctrl+Alt+Tab, Alt+Super+Tab | Show all windows |
| Alt+F4 | Close |
| Super+D | Show the desktop, and the windows again |
| Super+M, Super+Shift+M | Minimize all windows of the workspace, bring them back |
| Super+Home | Minimize all but the active window |
| Super+S | [Search everywhere](PANEL-AND-DOCK.md#search), and close the search again |
| Super+P | [Choose which monitors show what](PANEL-AND-DOCK.md#implemented-oneros-panel) |
| Ctrl+Alt+Shift+End | [Restart a shell that hangs](SESSION.md#when-the-shell-hangs); applications stay |
| Keys for volume and light | [Change them](ACTION-CENTER.md#keys-for-volume-and-light) |
| Super+L | [Lock the screen](LOCK-SCREEN.md) |
| Super+Left, Super+Right | Left or right half of the screen |
| Super+Up | From a half to a quarter, or maximize |
| Super+Down | From a half to a quarter, restore, or minimize |
| Super+F | Fullscreen on or off |
| Super+1…4 | Go to a workspace |
| Super+Shift+1…4 | Send the window to a workspace |
| Super+PageUp, Super+PageDown | Go to the workspace before or after |
| Super+Shift+PageUp, Super+Shift+PageDown | Take the window along there |
| Alt+left button | Move the window from anywhere inside it |
| Alt+right button | Resize it from the nearest corner |

Shortcuts and the number of workspaces are fixed for now. The accent colour comes from `~/.config/oneros/appearance.conf`, or the file given with `--appearance`. This set is agreed for now (D-027).

While switching, the arrow keys left and right also choose, down goes from an application to its windows and up goes back. Enter or letting go of the held key accepts, and Esc cancels.

Dragging a title bar moves the window, and a double click maximizes it. Buttons act when released, so a press can be taken back.

## Behaviour

- New windows appear in the centre of the monitor with the pointer and get the focus. Dialogs appear over their parent, stay above it and follow it when it is minimized or moved to another workspace.
- Windows larger than the free space are made smaller, unless they have a fixed size. A title bar cannot be moved out of reach.
- Maximized windows leave out the space reserved by panels. A panel that reserves nearly the whole monitor is ignored.
- A fullscreen window covers panels while it is active.
- When a monitor disappears, its windows move to a remaining one. A window that would be cut off by a smaller resolution moves back, and shrinks if it has to.

## Switching

The rules are in `oneros-core` (D-035). An application is all windows with the same `WM_CLASS`; a window without one counts for itself. Alt+Tab offers one window for each application, the one used last that is not minimized. Only the current workspace takes part, unless `switcher = all` is set in `appearance.conf`.

The window that is chosen comes to the front at once, so switching works without the panel. For the panel, the root window has the property `_ONEROS_SWITCHER` (32-bit numbers): 1 if these are the windows of one application or else 0, the position of the chosen window, then the windows. It is empty when nothing is being switched. The panel shows it after 120 ms, so a quick Alt+Tab draws nothing. `_NET_ACTIVE_WINDOW` sent meanwhile ends the switch, which is how a click in it chooses.

For the keys for volume and light it sends `_ONEROS_ADJUST` to the root window, with the number of the key in the list of `oneros-core/src/adjust.rs`, and keeps the keyboard, so that the keys repeat.

For the overview, `oneros-wm` releases the keyboard and sends the client message `_ONEROS_OVERVIEW` to the root window. Without a panel nothing happens. The overview itself is described in [PANEL-AND-DOCK.md](PANEL-AND-DOCK.md).

## Snapping

A window can fill a half or a quarter of its monitor, 8 pixels away from the edges and from its neighbour (D-036). It keeps its size from before for the way back:

| From | Left | Right | Up | Down |
|---|---|---|---|---|
| Free | left half | right half | maximized | minimized |
| Left half | | free | upper left | lower left |
| Upper left | | upper right | maximized | left half |
| Lower left | | lower right | left half | minimized |
| Maximized | left half | right half | free | free |

The right side mirrors the left. Dragging a window to the left or right edge of the monitor chooses the half there, or a quarter near the corners, and dragging it to the top maximizes. A translucent area in the accent colour shows the place before the button is released. X11 has no translucent windows without a compositing manager, so `oneros-wm` puts a picture of the windows and wallpaper there together, with RENDER on the server. It is made once for each place: what changes behind it meanwhile does not show.

Once a window fills a half and the other one is free, the panel shows there which windows could fill it. After an arrow key it waits until Super is up, so that another arrow still works. For this the root window gets the property `_ONEROS_SNAP_OFFER` (32-bit numbers): the half (1 left, 2 right), its x, y, width and height, then the windows. The reader deletes it. The answer is the client message `_ONEROS_SNAP` for the chosen window with the part of the screen, as in `_ONEROS_FLOATING`, and a point on the monitor.

## Pictures of windows

`oneros-wm` lets the server keep the whole content of each frame (Composite, automatic redirection), except of fullscreen windows. The server still shows the windows itself, so this is no compositing manager. Others can then read windows that are covered (D-040). It costs memory in the server: four bytes for each pixel of every window that is shown.

`snapping = off` in `appearance.conf` turns both off. Super+Up and Super+Down then maximize and minimize. Windows of a fixed size do not snap. After a crash the next window manager finds snapped windows in the fifth number of `_ONEROS_FLOATING`.

## Panels that go out of the way

A panel that hides from windows reserves no space and has the property `_ONEROS_BAR_AREA` (32-bit numbers): x, y, width and height of its place while it is shown. The window manager answers with `_ONEROS_BAR_TOUCHED` on the same window: 1 while a visible window reaches into that place, otherwise 0.

## Covered windows

Every window has the property `_ONEROS_COVERED` (one 32-bit number): 1 while it lies completely behind one other window, otherwise 0. The applications of OnerOS then stop drawing. The visibility events of the X server cannot tell this, because the window manager redirects windows to have their pictures. Windows without our frame may have holes or shadows, so they cover nothing.

## Frames

Frames follow the layout `oneros-2026`: a dark title bar of 32 pixels with a centred title, a line of two pixels around the window and rounded corners. The line has the accent colour on the active window. Maximized windows have only the title bar.

`frames` in `appearance.conf`, or "Ramka" in the settings, chooses one of three sizes. A change applies at once, and the content of the windows keeps its size:

| `frames` | Title bar | Line |
|---|---|---|
| `large` (default) | 32 pixels | 2 pixels |
| `small` | 24 pixels | 1 pixel |
| `none` | 32 pixels | none |

With `none` only the coloured line goes: the title bar with its buttons and the round corners stay, and the edges can still be grabbed. The active window is then told by its brighter title.

- An invisible window reaches 5 pixels beyond the frame, so that the thin edges can be grabbed.
- The SHAPE extension cuts the corners. It only knows whole pixels, so the pixels on the curve are mixed with what lies behind, which is read from the screen next to them. This happens when a window moves, resizes or changes its place in the stack, and again 80 ms and about a second later. If something behind changes by itself, those few pixels keep the old colour until then. On a server without SHAPE the corners are square.
- Windows of GTK that draw their own title bar get the line and the corners, but no title bar. They are recognized by `_GTK_THEME_VARIANT`, the type normal or dialog, and no space reserved for a shadow. Other windows that ask for no frame, such as games and splash screens, get nothing. Programs that draw their own title bar without GTK therefore stay square.
- Menus and tooltips of applications get round corners by SHAPE alone, without smoothing, unless they have a shape or transparent parts.
- Titles use the font of the shell. On screens with other than 24 bits per pixel the title bar stays empty, but its buttons work.

## Transparent windows

Some applications draw a shadow around their menus and need a compositing manager to show it. Without one (D-016), the X server shows it in black. `oneros-wm` therefore cuts off the parts of such windows that are more than half transparent: there is no shadow, but no black edge either.

This applies to windows with an alpha channel that have no frame of ours, and not to those that set their own shape. The window is read again when it changes, at most once a second if it keeps changing. A menu that has drawn nothing yet stays hidden for up to 3 seconds: GTK 4 needed over one for its first menu with software rendering. A menu that grows by animation without resizing its window could be cut too early; none has been seen so far.

Menus stay invisible until they have drawn something, or for a quarter of a second at most, so that no black flashes up. This uses the Composite extension for the moment of opening only. While a compositing manager runs, all of this is off. Tried with Audacity 4, which uses Qt.

## For panels and docks

- Set `_NET_WM_WINDOW_TYPE` to `_NET_WM_WINDOW_TYPE_DOCK` and reserve space with `_NET_WM_STRUT_PARTIAL`. Such windows get no frame and no focus, choose their own position, and stay above normal windows.
- Read `_NET_CLIENT_LIST`, `_NET_ACTIVE_WINDOW`, `_NET_CURRENT_DESKTOP`, and each window's `_NET_WM_STATE` and `_NET_WM_DESKTOP`.
- Send `_NET_ACTIVE_WINDOW`, `_NET_CLOSE_WINDOW`, `_NET_CURRENT_DESKTOP`, `_NET_WM_DESKTOP`, `_NET_WM_STATE` or `WM_CHANGE_STATE` to the root window to act on them.

`_NET_SUPPORTED` lists everything that is implemented from the EWMH specification.

## Starting applications

Applications that the shell starts are children of `oneros-wm`, not of the panel. A panel appends commands to the property `_ONEROS_LAUNCH` (type of the same name, 8 bits) of a window of its own, and sends a client message `_ONEROS_LAUNCH` with that window to the root window. A command is the number of its words, then the words, each ended by a zero byte. The window manager reads and deletes the property and starts the commands directly, never through a shell. It ignores everything after the first mistake.

- `_NET_SUPPORTED` lists `_ONEROS_LAUNCH`. If no such window manager runs, the panel starts the program itself.
- Any program on the same X server can ask for this. That gives it nothing new, because X11 also lets it send keys to a terminal.
- Each application has its own process group and survives a crash of the window manager. A request sent in the moment of the crash is lost.

## After a crash

Applications keep running, and the session manager starts a new window manager. It restores position, size, snapping, stacking, focus, workspace, and the maximized, minimized and fullscreen states from window properties. `_ONEROS_FLOATING` is private and holds the frame geometry to return to.

## Cost

Measured on x86_64 under Xvfb, release build with one terminal: 3.9 MB (PSS) and a binary of 3.9 MB. About 3 MB of this is program code that the system can drop and read again; the heap takes 0.5 MB. Before titles were drawn with the font of the shell, it was 0.8 MB. No wakeups within 20 seconds when idle.

## Known gaps

- No tiling. A window is offered for a free half, not for quarters. Shortcuts cannot be changed.
- Any new window takes the focus, even while the user is typing.
- When the whole machine is overloaded, a very fast drag can stop short. Seen in 0.3 % of runs with 27 test sessions at once; the cause is unknown.
- An application that hangs cannot be closed by force.
- Resizing does not wait for slow applications to redraw.
- Not supported: windows on all workspaces, always on top, frames around shaped windows, moving and resizing by keyboard.
- Several monitors were tried only with a sealed Xorg and its driver `dummy`, not with real ones.
