# Prototypes

Throwaway code that answers the questions in [DISPLAY-BACKENDS.md](../OnerOS-DE-docs/docs/DISPLAY-BACKENDS.md). It is not the start of the real components, and has its own workspace so its dependencies stay out of the project.

```sh
nix develop --command make test-prototypes
```

This builds both and runs `check.py`, which tests the pass criteria in headless nested sessions. The host display is never used.

## X1: X11 window manager

`x11rb` only. Frames, focus, raise, move, resize, close, and recovery after a crash through the X11 save-set.

Missing: keyboard shortcuts, maximize, minimize, fullscreen, workspaces, tiling, transient and dock windows, multiple monitors, Unicode titles, most of ICCCM and EWMH.

## W1: Wayland compositor without OpenGL

Smithay 0.7.1 with its Pixman renderer, shown in an X11 window by our own code in `src/x11.rs`. Copies only damaged areas, at most once per 16.7 ms, and arms no timer while idle.

Missing: moving and resizing windows, server-side decorations, popup grabs, Xwayland, layer-shell, scaling, client cursors, MIT-SHM transfer, releasing keys when the window loses focus. Only 24-bit little-endian X11 screens.
