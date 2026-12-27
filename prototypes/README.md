# Prototypes

Throwaway code that answers the questions in [DISPLAY-BACKENDS.md](../OnerOS-DE-docs/docs/DISPLAY-BACKENDS.md) and [PANEL-AND-DOCK.md](../OnerOS-DE-docs/docs/PANEL-AND-DOCK.md). It is not the start of the real components, and has its own workspace so its dependencies stay out of the project.

```sh
nix develop --command make test-prototypes
```

This builds them and runs `check.py`, which tests the pass criteria in headless nested sessions. The host display is never used.

## X1: X11 window manager

`x11rb` only. Frames, focus, raise, move, resize, close, and recovery after a crash through the X11 save-set.

Missing: keyboard shortcuts, maximize, minimize, fullscreen, workspaces, tiling, transient and dock windows, multiple monitors, Unicode titles, most of ICCCM and EWMH.

## W1: Wayland compositor without OpenGL

Smithay 0.7.1 with its Pixman renderer, shown in an X11 window by our own code in `src/x11.rs`. Copies only damaged areas, at most once per 16.7 ms, and arms no timer while idle.

Missing: moving and resizing windows, server-side decorations, popup grabs, Xwayland, layer-shell, scaling, client cursors, MIT-SHM transfer, releasing keys when the window loses focus. Only 24-bit little-endian X11 screens.

## P1: top panel drawn on the CPU

`tiny-skia` for shapes and `cosmic-text` for text, in an X11 dock window. Shows and switches workspaces, and shows the time. `--scale 2` doubles the size; `--fonts all` registers every installed font.

The search field and the network, volume and battery icons are only drawn; they do nothing and show no real state. Missing: menus, keyboard use, reaction to changes of the screen size, other layouts, translations.
